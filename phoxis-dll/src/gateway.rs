//! Gateway hooks. Phoenix dispatches gateway events through a static table of {name, handler}; the installer lists the
//! handler slots we need (two identical table copies) after the function table. At load we swap each slot for a
//! wrapper that sees the event's raw JSON and either calls the original handler or drops the event.
//!
//! Handler ABI: fn(out: *mut u64, state, event: *const Event, cx) -> out. `*out = OK` with no other change is what the
//! original writes for a handled event.
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::json;

const OK: u64 = 0xffff_ffff_ffff_fffe;

// order must match GATEWAY_EVENTS in phoxis/plugins/settings_section.py
pub const READY: usize = 0;
pub const MESSAGE_DELETE: usize = 1;
pub const MESSAGE_DELETE_BULK: usize = 2;
pub const RELATIONSHIP_REMOVE: usize = 3;
pub const GUILD_DELETE: usize = 4;
pub const VOICE_STATE_UPDATE: usize = 5;
pub const MESSAGE_CREATE: usize = 6;
pub const MESSAGE_UPDATE: usize = 7;
pub const INITIAL_GUILD: usize = 8;
pub const GUILD_CREATE: usize = 9;
pub const RELATIONSHIP_ADD: usize = 10;
pub const CHANNEL_CREATE: usize = 11;
pub const CHANNEL_DELETE: usize = 12;
pub const CHANNEL_RECIPIENT_REMOVE: usize = 13;
/// USER_SETTINGS_PROTO_UPDATE, in a table of its own
pub const SETTINGS: usize = 14;
const EVENTS: usize = 15;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event {
    name: *const u8,
    name_len: usize,
    json: *const u8,
    json_len: usize,
    rest: [u64; 4], // copied along unchanged when we hand Discord a modified event
}

/// What a plugin wants done with an event.
enum Act {
    Pass,
    Drop,
    /// hand Discord this JSON instead
    Replace(String),
    /// show a deleted message as an edit to it, with this full message JSON
    DeleteAsUpdate(String),
    /// put a deleted message back as a new one (your own: Discord has already taken it off the screen itself)
    DeleteAsCreate(String),
}

type Handler = extern "C" fn(*mut u64, *mut c_void, *const Event, *mut c_void) -> *mut u64;

static ORIGINAL: [AtomicUsize; EVENTS] = [const { AtomicUsize::new(0) }; EVENTS];

extern "C" fn wrapper<const E: usize>(out: *mut u64, state: *mut c_void, ev: *const Event, cx: *mut c_void) -> *mut u64 {
    let json = unsafe { std::str::from_utf8(std::slice::from_raw_parts((*ev).json, (*ev).json_len)).unwrap_or("") };
    let call = |e: usize, ev: *const Event| -> *mut u64 {
        match ORIGINAL[e].load(Ordering::Relaxed) {
            0 => unsafe {
                *out = OK;
                out
            },
            f => {
                let f: Handler = unsafe { std::mem::transmute(f) };
                f(out, state, ev, cx)
            }
        }
    };
    if E == SETTINGS {
        crate::theme::settings_changed(); // the theme may have changed
        crate::gameactivity::on_settings_event(json);
        return call(E, ev);
    }
    if E == MESSAGE_CREATE || E == MESSAGE_UPDATE || E == MESSAGE_DELETE {
        let pending: Vec<(usize, String)> = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
        for (e, j) in &pending {
            let mut fake = unsafe { *ev };
            let name: &str = if *e == MESSAGE_DELETE { "MESSAGE_DELETE" } else { "MESSAGE_UPDATE" };
            (fake.name, fake.name_len) = (name.as_ptr(), name.len());
            (fake.json, fake.json_len) = (j.as_ptr(), j.len());
            call(*e, &fake);
        }
    }
    // FakeNitro shows fake emoji/sticker links as the real thing; MessageLogger then sees the shown version
    let shown = if E == MESSAGE_CREATE || E == MESSAGE_UPDATE { crate::fakenitro::rewrite_incoming(json) } else { None };
    let json = shown.as_deref().unwrap_or(json);
    let act = match (on_event(E, json), message_logger(E, json)) {
        (true, _) => Act::Drop,
        (false, Act::Pass) => shown.clone().map_or(Act::Pass, Act::Replace),
        (false, act) => act,
    };
    match act {
        Act::Pass => call(E, ev),
        Act::Drop => unsafe {
            *out = OK;
            out
        },
        Act::Replace(j) => {
            let mut e2 = unsafe { *ev };
            (e2.json, e2.json_len) = (j.as_ptr(), j.len());
            call(E, &e2) // `j` outlives the call
        }
        Act::DeleteAsUpdate(j) => {
            let mut e2 = unsafe { *ev };
            (e2.name, e2.name_len) = ("MESSAGE_UPDATE".as_ptr(), 14);
            (e2.json, e2.json_len) = (j.as_ptr(), j.len());
            call(MESSAGE_UPDATE, &e2)
        }
        Act::DeleteAsCreate(j) => {
            let mut e2 = unsafe { *ev };
            (e2.name, e2.name_len) = ("MESSAGE_CREATE".as_ptr(), 14);
            (e2.json, e2.json_len) = (j.as_ptr(), j.len());
            call(MESSAGE_CREATE, &e2)
        }
    }
}

const WRAPPERS: [Handler; EVENTS] =
    [wrapper::<0>, wrapper::<1>, wrapper::<2>, wrapper::<3>, wrapper::<4>, wrapper::<5>, wrapper::<6>, wrapper::<7>, wrapper::<8>, wrapper::<9>,
     wrapper::<10>, wrapper::<11>, wrapper::<12>, wrapper::<13>, wrapper::<14>];

// ---- MessageLogger: deleted messages stay (in red), edits keep their old text (in gray) ----

struct Logged {
    json: String,         // the full message, as last seen
    author: String,
    history: Vec<String>, // earlier texts, oldest first
}

#[derive(Default)]
struct Log {
    map: HashMap<String, Logged>,
    order: std::collections::VecDeque<String>,
    /// deleted messages we keep showing: (message id, channel id, guild id, the message JSON as shown)
    deleted: Vec<(String, String, Option<String>, String)>,
    /// channels whose messages Discord has loaded
    loaded: std::collections::HashSet<String>,
    /// an empty channel's reply doesn't say which channel it is
    empty_loaded: bool,
}

impl Log {
    /// Adds a message, or its newer version; the oldest ones go when there are too many.
    fn add(&mut self, id: String, m: Logged) {
        if self.map.insert(id.clone(), m).is_none() {
            self.order.push_back(id);
            while self.order.len() > 5000 {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
    }

    /// The messages of a channel being opened: those sent while Discord was closed never came as an event.
    fn remember(&mut self, body: &str) {
        let msgs = json::objects(body);
        match msgs.first().and_then(|m| json::str_field(m, "channel_id")) {
            Some(channel) => drop(self.loaded.insert(channel)),
            None => self.empty_loaded = true,
        }
        for m in msgs.into_iter().rev() {
            let author = json::object(m, "author").and_then(|a| json::str_field(a, "id"));
            let (Some(id), Some(author)) = (json::str_field(m, "id"), author) else { continue };
            if !self.map.contains_key(&id) && !self.deleted.iter().any(|d| d.0 == id) {
                self.add(id, Logged { json: m.to_string(), author, history: vec![] });
                LOG_CHANGED.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn logged() -> std::sync::MutexGuard<'static, Log> {
    static L: std::sync::OnceLock<Mutex<Log>> = std::sync::OnceLock::new();
    L.get_or_init(|| {
        // what was logged before Discord restarted: messages loaded from history afterwards don't arrive as events,
        // so without this an edit or delete of them couldn't be shown
        std::thread::spawn(save_loop);
        Mutex::new(load_log())
    }).lock().unwrap_or_else(|e| e.into_inner())
}

/// The log on disk, one message per line: {"a": author, "h": [earlier texts], "m": message}.
fn log_path() -> std::path::PathBuf {
    crate::home().join("cache").join("messages.jsonl")
}

static LOG_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn load_log() -> Log {
    let mut l = Log::default();
    for line in std::fs::read_to_string(log_path()).unwrap_or_default().lines() {
        let (Some(author), Some(m)) = (json::str_field(line, "a"), json::object(line, "m")) else { continue };
        let Some(id) = json::str_field(m, "id") else { continue };
        // old versions from before the restart only with "Keep after restart"; the message itself always, so its
        // next edit or delete is still logged
        let history = if opt("keepAfterRestart", false) { json::field_array_strings(line, "h") } else { vec![] };
        if l.map.insert(id.clone(), Logged { json: m.to_string(), author, history }).is_none() {
            l.order.push_back(id);
        }
    }
    l
}

fn save_loop() {
    loop {
        // soon after each change: Discord can be closed seconds after you send something
        std::thread::sleep(std::time::Duration::from_millis(500));
        if !LOG_CHANGED.swap(false, Ordering::Relaxed) {
            continue;
        }
        let text = {
            let l = logged();
            l.order.iter().filter_map(|id| l.map.get(id)).map(|m| {
                let h = m.history.iter().map(|t| json::quote(t)).collect::<Vec<_>>().join(",");
                format!("{{\"a\":{},\"h\":[{h}],\"m\":{}}}\n", json::quote(&m.author), m.json)
            }).collect::<String>()
        };
        let path = log_path();
        let tmp = path.with_extension("tmp");
        let _ = std::fs::create_dir_all(crate::home().join("cache"));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn opt(key: &str, default: bool) -> bool {
    crate::option(&format!("MessageLogger.{key}")).map_or(default, |v| v == "1")
}

fn listed(key: &str, id: Option<&str>) -> bool {
    let Some(id) = id else { return false };
    crate::option(&format!("MessageLogger.{key}")).map_or(false, |l| l.split(|c: char| !c.is_ascii_digit()).any(|x| x == id))
}

/// The text with each earlier version as gray subtext ("-# "): above it, oldest first (like Vencord), or below it,
/// newest first.
/// `content` without the "-# old text (edited)" lines with_history adds, or None when it has none: your edit box
/// starts with them when you edit a message that has history.
pub fn strip_history(content: &str) -> Option<String> {
    let is_old = |l: &str| l.starts_with("-# ") && l.ends_with(" (edited)");
    content.lines().any(is_old).then(|| content.lines().filter(|l| !is_old(l)).collect::<Vec<_>>().join("\n"))
}

/// Discord's `edit_text(out: &mut String, message)`: the message's text for its edit box.
static EDIT_TEXT: AtomicUsize = AtomicUsize::new(0);

/// The edit box starts from the shown text: MessageLogger's old-version lines are taken out of it first.
extern "C" fn edit_text_hook(out: *mut [usize; 3], message: usize) -> *mut [usize; 3] {
    let f: extern "C" fn(*mut [usize; 3], usize) -> *mut [usize; 3] = unsafe { std::mem::transmute(EDIT_TEXT.load(Ordering::Relaxed)) };
    let r = f(out, message);
    if crate::enabled("MessageLogger") {
        unsafe {
            let [_cap, ptr, len] = *out; // Rust's String: capacity, pointer, length
            let text = std::str::from_utf8(std::slice::from_raw_parts(ptr as *const u8, len));
            if let Some(clean) = text.ok().and_then(strip_history).filter(|c| c.len() <= len) {
                // shorter: it fits the same buffer
                std::ptr::copy(clean.as_ptr(), ptr as *mut u8, clean.len());
                (*out)[2] = clean.len();
            }
        }
    }
    r
}

/// At login Discord tells the server which versions of each server's data it has cached, and gets only the changes back:
/// no server, channel, emoji or sticker names for the plugins. `mov r15, [rdx]` in the encoder of that map loads its
/// first node; made `xor r15d, r15d` the map is empty, so everything is sent.
pub fn full_servers(site: usize) {
    if unsafe { *(site as *const [u8; 3]) } == [0x4c, 0x8b, 0x3a] {
        unsafe { crate::write_mem(site, &[0x45, 0x31, 0xff]) };
    } else {
        crate::log("gateway: login data encoder not found; some server and emoji names may be missing");
    }
}

/// Points the edit box's `call edit_text` at `edit_text_hook`.
pub fn install_edit_text(call_site: usize, target: usize) {
    unsafe {
        if call_site == 0 || *(call_site as *const u8) != 0xe8 {
            crate::log("MessageLogger: edit box changed; old versions show up when you edit");
            return;
        }
        let Some(j) = crate::fakenitro::near_jump(edit_text_hook as *const () as usize) else { return };
        let rel = j as i64 - (call_site as i64 + 5);
        if rel.abs() >= 1 << 31 {
            return;
        }
        EDIT_TEXT.store(target, Ordering::Relaxed);
        crate::write_mem(call_site + 1, &(rel as i32).to_le_bytes());
    }
}

// ---- channels opened later: Phoenix loads their messages from the server (ops/history.rs), which knows nothing of
// deleted messages or old versions. The installer finds the parser of that reply (a JSON array of messages, newest
// first); its address is stored in the request by one `lea rax`, pointed here instead. ----

static HISTORY_PARSE: AtomicUsize = AtomicUsize::new(0);

/// The reply with MessageLogger's view put back: old versions above edited messages, deleted ones (in red) in their
/// place. None when there is nothing to change.
fn with_logged(body: &str) -> Option<String> {
    let mut l = logged();
    l.remember(body);
    merged(body, &l)
}

fn merged(body: &str, l: &Log) -> Option<String> {
    let msgs = json::objects(body);
    let channel = json::str_field(msgs.first()?, "channel_id")?;
    let id = |m: &str| json::str_field(m, "id").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let oldest = msgs.iter().map(|m| id(m)).min()?;
    let mut changed = false;
    let mut out: Vec<(u64, String)> = msgs.iter().map(|m| {
        let edited = json::str_field(m, "id").and_then(|i| l.map.get(&i)).filter(|x| !x.history.is_empty());
        match (edited, json::str_field(m, "content")) {
            (Some(x), Some(c)) => {
                changed = true;
                (id(m), json::with_field(m, "content", &json::quote(&with_history(&c, &x.history))))
            }
            _ => (id(m), m.to_string()),
        }
    }).collect();
    // shortcut: a deleted message newer than this page goes in too (it may be an older page); Discord keeps one per id
    for (d, ch, _, shown) in &l.deleted {
        let d_id = d.parse::<u64>().unwrap_or(0);
        if *ch == channel && d_id >= oldest {
            out.retain(|o| o.0 != d_id); // the server's reply can still hold a message deleted meanwhile
            out.push((d_id, shown.clone()));
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    out.sort_by(|a, b| b.0.cmp(&a.0)); // newest first, as the server sends them
    Some(format!("[{}]", out.into_iter().map(|o| o.1).collect::<Vec<_>>().join(",")))
}

extern "C" fn history_hook(out: usize, ptr: *const u8, len: usize) -> usize {
    let f: extern "C" fn(usize, *const u8, usize) -> usize = unsafe { std::mem::transmute(HISTORY_PARSE.load(Ordering::Relaxed)) };
    let body = unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) };
    match body.ok().filter(|_| crate::enabled("MessageLogger")).and_then(with_logged) {
        Some(new) => {
            // kept until the next reply, in case the parsed messages point into it
            static KEEP: Mutex<String> = Mutex::new(String::new());
            let mut keep = KEEP.lock().unwrap_or_else(|e| e.into_inner());
            *keep = new;
            f(out, keep.as_ptr(), keep.len())
        }
        None => f(out, ptr, len),
    }
}

/// Points the history request's `lea rax, [parser]` at `history_hook`.
pub fn install_history(lea: usize, parser: usize) {
    unsafe {
        if lea == 0 || std::slice::from_raw_parts(lea as *const u8, 3) != [0x48, 0x8d, 0x05] {
            crate::log("MessageLogger: history loading changed; channels opened later lose deleted messages");
            return;
        }
        let Some(j) = crate::fakenitro::near_jump(history_hook as *const () as usize) else { return };
        let rel = j as i64 - (lea as i64 + 7);
        if rel.abs() >= 1 << 31 {
            return;
        }
        HISTORY_PARSE.store(parser, Ordering::Relaxed);
        crate::write_mem(lea + 3, &(rel as i32).to_le_bytes());
    }
}

fn with_history(text: &str, history: &[String]) -> String {
    let olds: Vec<String> = history.iter().map(|old| {
        let old = if old.trim().is_empty() { "(empty)" } else { old.as_str() };
        old.lines().map(|l| format!("-# {l} (edited)")).collect::<Vec<_>>().join("\n")
    }).collect();
    if crate::option("MessageLogger.historyPosition").as_deref() == Some("below") {
        std::iter::once(text.to_string()).chain(olds.into_iter().rev()).collect::<Vec<_>>().join("\n")
    } else {
        olds.into_iter().chain(std::iter::once(text.to_string())).collect::<Vec<_>>().join("\n")
    }
}

/// Whether MessageLogger leaves this message alone (Vencord's ignore options).
fn ignored(m: &str) -> bool {
    let author = json::object(m, "author");
    (opt("ignoreBots", false) && author.and_then(|a| json::raw_field(a, "bot")).as_deref() == Some("true"))
        || (opt("ignoreWebhooks", false) && json::str_field(m, "webhook_id").is_some())
        || listed("ignoreUsers", author.and_then(|a| json::str_field(a, "id")).as_deref())
        || listed("ignoreChannels", json::str_field(m, "channel_id").as_deref())
        || listed("ignoreGuilds", json::str_field(m, "guild_id").as_deref())
}

/// Events to hand Discord's own handlers at the next message event: puts every logged message back as it really is.
static PENDING: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());

/// "Clear history": forgets old versions and deleted messages, and takes them off the screen.
pub fn clear_history() {
    let mut l = logged();
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    for (id, channel, guild, _) in l.deleted.drain(..) {
        let g = guild.map_or(String::new(), |g| format!(",\"guild_id\":{}", json::quote(&g)));
        pending.push((MESSAGE_DELETE, format!("{{\"id\":{},\"channel_id\":{}{g}}}", json::quote(&id), json::quote(&channel))));
    }
    for m in l.map.values_mut() {
        if !m.history.is_empty() {
            m.history.clear();
            pending.push((MESSAGE_UPDATE, m.json.clone()));
        }
    }
    LOG_CHANGED.store(true, Ordering::Relaxed);
}

fn message_logger(ev: usize, j: &str) -> Act {
    if !crate::enabled("MessageLogger") {
        return Act::Pass;
    }
    let me = world().me.clone();
    if matches!(ev, MESSAGE_CREATE | MESSAGE_UPDATE | MESSAGE_DELETE) {
        LOG_CHANGED.store(true, Ordering::Relaxed);
    }
    match ev {
        MESSAGE_CREATE => {
            let id = json::str_field(j, "id");
            let author = json::object(j, "author").and_then(|a| json::str_field(a, "id"));
            let (Some(id), Some(author)) = (id, author) else { return Act::Pass };
            logged().add(id, Logged { json: j.to_string(), author, history: vec![] });
            Act::Pass
        }
        MESSAGE_UPDATE => {
            let (Some(id), Some(new)) = (json::str_field(j, "id"), json::str_field(j, "content")) else { return Act::Pass };
            let mut l = logged();
            let Some(m) = l.map.get_mut(&id) else { return Act::Pass };
            let old = json::str_field(&m.json, "content").unwrap_or_default();
            m.json = json::with_field(&m.json, "content", &json::quote(&new));
            // your own edits get it too: Discord fills the edit box from the shown text, so the old lines are taken
            // out again when the edit is sent (strip_history, from fakenitro's body hook)
            if (m.author == me && opt("ignoreSelf", false)) || old == new || !opt("logEdits", true) || ignored(&m.json) {
                return Act::Pass;
            }
            m.history.push(old);
            Act::Replace(json::with_field(j, "content", &json::quote(&with_history(&new, &m.history))))
        }
        MESSAGE_DELETE => {
            let Some(id) = json::str_field(j, "id") else { return Act::Drop };
            let mut l = logged();
            let Some(mut m) = l.map.remove(&id) else {
                crate::log("MessageLogger: a message it never saw was deleted");
                return Act::Drop; // not seen since start: just keep it
            };
            if let (None, Some(g)) = (json::str_field(&m.json, "guild_id"), json::str_field(j, "guild_id")) {
                m.json = json::with_field(&m.json, "guild_id", &json::quote(&g)); // messages from history don't name it
            }
            if (m.author == me && opt("ignoreSelf", false)) || !opt("logDeletes", true) || ignored(&m.json) {
                return Act::Pass;
            }
            // every line gets the underline+strikethrough marker that redtext.rs turns into plain red text
            let text = json::str_field(&m.json, "content").unwrap_or_default();
            let red = text.lines().map(crate::redtext::mark).collect::<Vec<_>>().join("\n");
            let shown = with_history(&red, &m.history);
            let j = json::with_field(&m.json, "content", &json::quote(&shown));
            let mut hidden = false;
            if let Some(channel) = json::str_field(&m.json, "channel_id") {
                // Not opened yet: Discord's early copy of the message can win over the red one when it is, so that
                // goes, and history_hook puts the red one in.
                // shortcut: after an empty channel was opened this can't be told, so the copy stays
                hidden = !l.empty_loaded && !l.loaded.contains(&channel);
                l.deleted.push((id, channel, json::str_field(&m.json, "guild_id"), j.clone()));
            }
            if hidden { Act::Pass } else if m.author == me { Act::DeleteAsCreate(j) } else { Act::DeleteAsUpdate(j) }
        }
        MESSAGE_DELETE_BULK => if opt("logDeletes", true) { Act::Drop } else { Act::Pass },
        _ => Act::Pass,
    }
}

/// Swaps the listed handler slots for our wrappers. `slots` is [(event, absolute slot address)].
pub fn install(slots: &[(usize, usize)]) {
    for &(ev, slot) in slots {
        if ev >= EVENTS {
            continue;
        }
        unsafe {
            let old = *(slot as *const usize);
            if old != WRAPPERS[ev] as usize {
                let _ = ORIGINAL[ev].compare_exchange(0, old, Ordering::SeqCst, Ordering::SeqCst);
                crate::write_mem(slot, &(WRAPPERS[ev] as usize).to_le_bytes());
            }
        }
    }
}

// ---- state learned from events ----

#[derive(Default)]
struct World {
    me: String,
    names: HashMap<String, String>,   // user id -> display name
    guilds: HashMap<String, String>,  // guild id -> name
    voice: HashMap<String, String>,   // user id -> voice channel id
}

fn world() -> std::sync::MutexGuard<'static, World> {
    static W: std::sync::OnceLock<Mutex<World>> = std::sync::OnceLock::new();
    // a panic elsewhere can't leave World in a state that matters here; keep going
    W.get_or_init(|| Mutex::new(World { me: stored_me(), ..Default::default() })).lock().unwrap_or_else(|e| e.into_inner())
}

/// Your user id before any event names it: Phoenix keeps each signed-in account's cache in
/// <Discord's install root>\phoenix\store\<user id>; the most recently used one is you.
fn stored_me() -> String {
    let exe = std::env::current_exe().unwrap_or_default(); // <install root>\phoenix-<version>\Discord.exe
    let Some(root) = exe.ancestors().nth(2) else { return String::new() };
    let dir = root.join("phoenix").join("store");
    std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Servers seen in INITIAL_GUILD / GUILD_CREATE so far: (id, name).
pub fn known_guilds() -> Vec<(String, String)> {
    world().guilds.iter().map(|(id, name)| (id.clone(), name.clone())).collect()
}

fn display_name(user: &str) -> Option<String> {
    json::str_field(user, "global_name").or_else(|| json::str_field(user, "username"))
}

/// Runs a gateway event through the plugins without Discord seeing it, for testing with made-up events
/// (e.g. from Frida). Returns 1 if the plugins would drop it.
#[no_mangle]
pub fn me() -> String {
    world().me.clone()
}

#[no_mangle]
pub extern "C" fn phoxis_debug_event(ev: usize, json: *const u8, len: usize) -> u32 {
    let j = unsafe { std::str::from_utf8(std::slice::from_raw_parts(json, len)).unwrap_or("") };
    on_event(ev, j) as u32
}

/// A READY, from the decoder hook (relationships.rs): the gateway handler table never sees it.
pub fn on_ready(j: &str) {
    on_event(READY, j);
    crate::relationships::on_ready(j);
}

/// Returns true to drop the event.
fn on_event(ev: usize, j: &str) -> bool {
    match ev {
        INITIAL_GUILD | GUILD_CREATE => {
            // Phoenix parses READY itself; each server's data arrives here instead
            let g = json::object(j, "guild").unwrap_or(j);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| crate::log(&format!("gateway: server data arrives through event {ev}")));
            crate::fakenitro::on_guild(g);
            crate::vcnarrator::on_guild(g);
            let mut w = world();
            let props = json::object(g, "properties").unwrap_or(g);
            if let (Some(id), Some(n)) = (json::str_field(g, "id"), json::str_field(props, "name")) {
                crate::relationships::live_guild(&id, Some(n.clone()), true);
                w.guilds.insert(id, n);
            }
            for vs in json::array_objects(g, "voice_states") {
                if let (Some(u), Some(c)) = (json::str_field(vs, "user_id"), json::str_field(vs, "channel_id")) {
                    w.voice.insert(u, c);
                }
            }
            for m in json::array_objects(g, "members") {
                if let Some(u) = json::object(m, "user") {
                    if let (Some(id), Some(n)) = (json::str_field(u, "id"), display_name(u)) {
                        w.names.entry(id).or_insert(n);
                    }
                }
            }
            false
        }
        MESSAGE_CREATE => {
            // your own user id: the echo of a message you sent carries the nonce we saw going out
            if let Some(nonce) = json::str_field(j, "nonce") {
                if crate::fakenitro::sent_nonce(&nonce) {
                    if let Some(id) = json::object(j, "author").and_then(|a| json::str_field(a, "id")) {
                        world().me = id;
                    }
                }
            }
            false
        }
        READY => {
            crate::fakenitro::on_ready(j);
            let mut w = world();
            if let Some(user) = json::object(j, "user") {
                w.me = json::str_field(user, "id").unwrap_or_default();
            }
            for u in json::array_objects(j, "users") {
                if let (Some(id), Some(n)) = (json::str_field(u, "id"), display_name(u)) {
                    w.names.insert(id, n);
                }
            }
            for g in json::array_objects(j, "guilds") {
                let props = json::object(g, "properties").unwrap_or(g);
                if let (Some(id), Some(n)) = (json::str_field(g, "id"), json::str_field(props, "name")) {
                    w.guilds.insert(id, n);
                }
                for vs in json::array_objects(g, "voice_states") {
                    if let (Some(u), Some(c)) = (json::str_field(vs, "user_id"), json::str_field(vs, "channel_id")) {
                        w.voice.insert(u, c);
                    }
                }
            }
            false
        }
        RELATIONSHIP_ADD => {
            if json::raw_field(j, "type").as_deref() == Some("1") {
                if let Some(id) = json::str_field(j, "id") {
                    let name = json::object(j, "user").and_then(display_name);
                    crate::relationships::live_friend(&id, name, true);
                }
            }
            false
        }
        CHANNEL_CREATE => {
            if json::raw_field(j, "type").as_deref() == Some("3") {
                if let Some(id) = json::str_field(j, "id") {
                    crate::relationships::live_group(&id, &crate::relationships::group_title(j), true);
                }
            }
            false
        }
        CHANNEL_DELETE => {
            if json::raw_field(j, "type").as_deref() == Some("3") {
                if let Some(id) = json::str_field(j, "id") {
                    let name = crate::relationships::live_group(&id, "", false).unwrap_or_else(|| crate::relationships::group_title(j));
                    if crate::enabled("RelationshipNotifier") {
                        crate::notify::show("Group DM removed", &format!("You are no longer in the group {name}."));
                    }
                }
            }
            false
        }
        CHANNEL_RECIPIENT_REMOVE => {
            // someone left or was removed from a group DM; only you being removed matters here
            let who = json::object(j, "user").and_then(|u| json::str_field(u, "id"));
            if who.is_some() && who == Some(world().me.clone()) && crate::enabled("RelationshipNotifier") {
                if let Some(id) = json::str_field(j, "channel_id") {
                    let name = crate::relationships::live_group(&id, "", false).unwrap_or_else(|| "a group DM".into());
                    crate::notify::show("Group DM removed", &format!("You were removed from the group {name}."));
                }
            }
            false
        }
        RELATIONSHIP_REMOVE => {
            if let Some(id) = json::str_field(j, "id") {
                crate::relationships::live_friend(&id, None, false);
            }
            if crate::enabled("RelationshipNotifier") {
                let id = json::str_field(j, "id").unwrap_or_default();
                let name = world().names.get(&id).cloned().unwrap_or_else(|| format!("User {id}"));
                let text = match json::raw_field(j, "type").as_deref() {
                    Some("3") => format!("{name}'s friend request was removed."),
                    Some("4") => format!("Your friend request to {name} was removed."),
                    _ => format!("{name} is no longer on your friends list."),
                };
                crate::notify::show("Friend removed", &text);
            }
            false
        }
        GUILD_DELETE => {
            if json::raw_field(j, "unavailable").as_deref() != Some("true") {
                crate::relationships::live_guild(&json::str_field(j, "id").unwrap_or_default(), None, false);
            }
            if crate::enabled("RelationshipNotifier") && json::raw_field(j, "unavailable").as_deref() != Some("true") {
                let id = json::str_field(j, "id").unwrap_or_default();
                let name = world().guilds.remove(&id).unwrap_or_else(|| format!("Server {id}"));
                crate::notify::show("Server removed", &format!("You are no longer in {name}."));
            }
            false
        }
        VOICE_STATE_UPDATE => {
            let user = json::str_field(j, "user_id").unwrap_or_default();
            let channel = json::str_field(j, "channel_id"); // None when leaving voice
            let mut w = world();
            if let Some(n) = json::object(j, "member").and_then(|m| json::object(m, "user")).and_then(display_name) {
                w.names.insert(user.clone(), n);
            }
            let mine = w.voice.get(&w.me).cloned();
            let before = match &channel {
                Some(c) => w.voice.insert(user.clone(), c.clone()),
                None => w.voice.remove(&user),
            };
            if crate::enabled("VcNarrator") {
                let name = w.names.get(&user).cloned();
                crate::vcnarrator::on_voice(j, &user, &w.me, before.as_deref(), channel.as_deref(), mine.as_deref(), name.as_deref());
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_saved_line() {
        let line = r#"{"a":"1","h":["old \"one\""],"m":{"id":"5","content":"x","author":{"id":"1"}}}"#;
        let m = json::object(line, "m").unwrap();
        assert_eq!(json::str_field(m, "id").as_deref(), Some("5"));
        assert_eq!(json::field_array_strings(line, "h"), vec!["old \"one\"".to_string()]);
        assert_eq!(json::str_field(line, "a").as_deref(), Some("1"));
    }

    #[test]
    fn strips_history() {
        assert_eq!(strip_history("-# hi (edited)\nhello").as_deref(), Some("hello"));
        assert_eq!(strip_history("plain"), None);
    }

    #[test]
    fn history_reply_gets_the_log_back() {
        let mut l = Log::default();
        l.map.insert("20".into(), Logged { json: String::new(), author: "1".into(), history: vec!["old".into()] });
        l.deleted.push(("25".into(), "9".into(), None, r#"{"id":"25","channel_id":"9","content":"gone"}"#.into()));
        l.deleted.push(("5".into(), "9".into(), None, r#"{"id":"5","channel_id":"9","content":"older"}"#.into()));
        let body = r#"[{"id":"30","channel_id":"9","content":"a"},{"id":"20","channel_id":"9","content":"new"}]"#;
        let out = merged(body, &l).unwrap();
        let ids: Vec<String> = json::objects(&out).iter().filter_map(|m| json::str_field(m, "id")).collect();
        assert_eq!(ids, ["30", "25", "20"]); // 5 is older than this page
        assert!(json::objects(&out)[2].contains("old (edited)"));
        let stale = merged(r#"[{"id":"25","channel_id":"9","content":"still here"}]"#, &l).unwrap();
        assert!(stale.contains("gone") && !stale.contains("still here"));
        assert_eq!(merged(r#"[{"id":"1","channel_id":"8","content":"x"}]"#, &l), None);
    }

    #[test]
    fn remembers_loaded_messages() {
        let mut l = Log::default();
        l.add("20".into(), Logged { json: "seen live".into(), author: "1".into(), history: vec!["old".into()] });
        l.remember(r#"[{"id":"30","content":"b","author":{"id":"2"}},{"id":"20","content":"a","author":{"id":"1"}},{"id":"10","content":"c","author":{"id":"2"}}]"#);
        assert!(l.empty_loaded && l.loaded.is_empty()); // these don't name their channel
        l.remember(r#"[{"id":"30","channel_id":"9","author":{"id":"2"}}]"#);
        assert!(l.loaded.contains("9"));
        assert_eq!(l.order, ["20", "10", "30"]); // oldest first, and what came live stays
        assert_eq!((l.map["20"].json.as_str(), l.map["30"].author.as_str()), ("seen live", "2"));
    }
}
