//! phoxis.dll: loaded by a patched Discord.exe (Phoenix). Draws the Phoxis settings pages with Discord's own GPUI
//! building blocks and runs the plugins that change Discord at runtime.
//!
//! The installer finds every Discord function used here and writes their RVAs into a table at the start of the
//! exe's `.phoxis` section (see phoxis/plugins/settings_section.py). The order of `F` must match FN_ORDER there.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

mod backup;
mod blockupdates;
mod dblclick;
mod emoji;
mod emojifont;
pub(crate) mod filterbar;
mod fakenitro;
mod gameactivity;
mod notrack;
mod relationships;
mod vcnarrator;
mod voice;
pub(crate) mod frames;
pub(crate) mod redtext;
pub(crate) mod gateway;
mod json;
mod native;
mod textedit;
mod icons;
mod theme;
mod notify;
mod popup;
pub(crate) mod rpc;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *const u8;
    fn VirtualProtect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(hwnd: *mut c_void, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum F {
    Plain, Div, Heading, Body, ChildText, ChildDiv,
    Button, AnyEl, TypingRoute, FrameEncode, LoginEncodeCall, Alloc, IdleLimit, IdleLimitPoll, TypingNames, LineShape, GlyphLayers, GlyphBounds, GlyphRaster, GuildVersions, BodyCopyCall, BodyCopy,
    TextCol, SwitchNew, SwitchOnClick, SwitchEl, ChildButton, ChildEl, StyleOf, PanelChild,
    ReadySlot, StreamAllowed, NitroThemes, NitroThemeEditor, NitroIcons, CallIdle, VolScale, VolClamp,
    SciRoute, MetricsRoute, Dsn1, Dsn2, SciEvent, TrustLink, DangerExt,
    NodeNew, NodeStyle, IconChild, NodeId,
    PrivacySeen, PrivacySet, SessionOf, SessionIds, ThemeOf, HostChild, AssetSlot, ImageSource, Img, ImgAny,
    StyleDefault, CanvasAny, DeferredAny, Anchored, AnchoredChild, AnchoredAny, EditTextCall, EditText, HistoryLea, HistoryParse,
    // struct offsets, not addresses: read them with `off`
    ButtonClick, ButtonIcon, ButtonIconOnly, ButtonVariant, SwitchClick, ImgStyle,
    // indexes into CALLER_REGS: the registers holding window and app where the user panel's card is added
    HostWindow, HostApp,
}
const F_COUNT: usize = F::HostApp as usize + 1;
const GITHUB: &str = "https://github.com/Poksyt/Phoxis";
const PAGE_PHOXIS: u8 = 22;
const PAGE_BACKUP: u8 = 24;
const ICON_SETTINGS: &str = "Settings";
const ICON_INFO: &str = "CircleInformation";
const ICON_CHEVRON_DOWN: &str = "ChevronSmallDown";
/// Label of the search field's invisible click target: about as wide as the field (a longer one gets cut to "...").
const SPACES: &str = "                                                                                                                                                  ";

struct Host {
    base: usize,
    rva: Vec<u32>,
    gateway: Vec<(usize, usize)>, // (event, absolute handler slot address)
}

/// (address, virtual size) of one of Discord.exe's sections, by its 8-byte name.
pub(crate) fn section(name: &[u8; 8]) -> Option<(usize, usize)> {
    unsafe {
        let base = GetModuleHandleW(std::ptr::null());
        let pe = base.add(*(base.add(0x3c) as *const u32) as usize);
        let n = *(pe.add(6) as *const u16) as usize;
        let sec0 = pe.add(24 + *(pe.add(20) as *const u16) as usize);
        (0..n).map(|i| sec0.add(40 * i)).find(|s| std::slice::from_raw_parts(*s, 8) == name).map(|s| {
            (base as usize + *(s.add(12) as *const u32) as usize, *(s.add(8) as *const u32) as usize)
        })
    }
}

pub(crate) fn image_base() -> usize {
    unsafe { GetModuleHandleW(std::ptr::null()) as usize }
}

fn host() -> Option<&'static Host> {
    static H: OnceLock<Option<Host>> = OnceLock::new();
    H.get_or_init(|| unsafe {
        let base = GetModuleHandleW(std::ptr::null());
        let pe = base.add(*(base.add(0x3c) as *const u32) as usize);
        let n = *(pe.add(6) as *const u16) as usize;
        let sec0 = pe.add(24 + *(pe.add(20) as *const u16) as usize);
        for i in 0..n {
            let s = sec0.add(40 * i);
            if std::slice::from_raw_parts(s, 8) == b".phoxis\0" {
                let t = base.add(*(s.add(12) as *const u32) as usize);
                if std::slice::from_raw_parts(t, 8) != b"PHOXIS01" {
                    return None;
                }
                let count = *(t.add(8) as *const u32) as usize;
                if count != F_COUNT {
                    return None;
                }
                let rva = (0..count).map(|k| *(t.add(12 + 4 * k) as *const u32)).collect();
                let g = t.add(12 + 4 * count);
                let gateway = (0..*(g as *const u32) as usize)
                    .map(|k| {
                        let e = g.add(4 + 8 * k) as *const u32;
                        (*e as usize, base as usize + *e.add(1) as usize)
                    })
                    .collect();
                return Some(Host { base: base as usize, rva, gateway });
            }
        }
        None
    })
    .as_ref()
}

fn at(f: F) -> usize {
    let h = host().expect("phoxis table");
    h.base + h.rva[f as usize] as usize
}

/// A field's offset in one of Discord's structs, from the installer's table.
fn off(f: F) -> usize {
    host().expect("phoxis table").rva[f as usize] as usize
}

// ---- settings: %APPDATA%\Phoxis\settings.json, Vencord-style {"plugins": {"Name": {"enabled": bool, "option": ...}}};
// kept in memory as a flat map ("Name" = 1/0, "Name.option" = value). Edits to the file apply within a second ----

pub(crate) fn home() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("Phoxis")
}

fn settings_path() -> std::path::PathBuf {
    home().join("settings.json")
}

/// The flat map from settings.json text; None if it isn't a Phoxis settings file.
fn parse_settings(text: &str) -> Option<BTreeMap<String, String>> {
    let plugins = json::object(text, "plugins")?;
    let mut map = BTreeMap::new();
    for (name, obj) in json::entries(plugins) {
        for (k, v) in json::entries(obj) {
            let v = match v {
                "true" => "1".to_string(),
                "false" => "0".to_string(),
                _ if v.starts_with('"') => json::str_field(&format!("{{\"v\":{v}}}"), "v").unwrap_or_default(),
                _ => v.to_string(),
            };
            map.insert(if k == "enabled" { name.clone() } else { format!("{name}.{k}") }, v);
        }
    }
    Some(map)
}

fn settings_json(map: &BTreeMap<String, String>) -> String {
    let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (k, v) in map {
        match k.split_once('.') {
            None => by.entry(k).or_default().insert(0, format!("\"enabled\": {}", v == "1")),
            Some((name, key)) => by.entry(name).or_default().push(format!("{}: {}", json::quote(key), json::quote(v))),
        }
    }
    let plugins: Vec<String> = by.iter().map(|(n, f)| format!("    {}: {{\n      {}\n    }}", json::quote(n), f.join(",\n      "))).collect();
    format!("{{\n  \"plugins\": {{\n{}\n  }}\n}}\n", plugins.join(",\n"))
}

struct Settings {
    map: BTreeMap<String, String>,
    mtime: Option<std::time::SystemTime>,
    checked: Option<std::time::Instant>,
}

fn with_settings<R>(f: impl FnOnce(&mut BTreeMap<String, String>) -> R) -> R {
    static S: Mutex<Settings> = Mutex::new(Settings { map: BTreeMap::new(), mtime: None, checked: None });
    let mut s = S.lock().unwrap();
    if s.checked.map_or(true, |t| t.elapsed().as_millis() > 1000) {
        s.checked = Some(std::time::Instant::now());
        let old = home().join("settings.txt"); // the 0.1 format, key=value lines
        if !settings_path().exists() && old.exists() {
            let text = std::fs::read_to_string(&old).unwrap_or_default();
            let map: BTreeMap<String, String> =
                text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect();
            if std::fs::write(settings_path(), settings_json(&map)).is_ok() {
                let _ = std::fs::remove_file(old);
            }
        }
        let mtime = std::fs::metadata(settings_path()).and_then(|m| m.modified()).ok();
        if mtime != s.mtime {
            let text = std::fs::read_to_string(settings_path()).unwrap_or_default();
            if let Some(map) = parse_settings(&text) {
                s.map = map;
            } else if !text.trim().is_empty() {
                log("settings.json is not valid; keeping the previous settings");
            } else {
                s.map.clear();
            }
            s.mtime = mtime;
        }
    }
    f(&mut s.map)
}

pub(crate) fn option(key: &str) -> Option<String> {
    with_settings(|m| m.get(key).cloned())
}

/// Every plugin starts off.
pub(crate) fn enabled(plugin: &str) -> bool {
    option(plugin).map_or(false, |v| v == "1")
}

fn set_enabled(plugin: &str, on: bool) {
    set_option(plugin, if on { "1" } else { "0" });
}

pub(crate) fn set_option(key: &str, value: &str) {
    with_settings(|m| {
        m.insert(key.into(), value.into());
        let _ = std::fs::create_dir_all(home());
        let _ = std::fs::write(settings_path(), settings_json(m));
    });
}

/// Replaces all settings with a settings file's (Backup & Restore); false if it isn't one.
pub(crate) fn import_settings(text: &str) -> bool {
    let Some(map) = parse_settings(text) else { return false };
    with_settings(|m| {
        *m = map;
        let _ = std::fs::write(settings_path(), settings_json(m));
    });
    for p in PLUGINS {
        (p.apply)(enabled(p.name));
    }
    true
}

pub(crate) fn export_settings() -> String {
    with_settings(|m| settings_json(m))
}

/// Appends a line to %APPDATA%\Phoxis\phoxis.log.
pub(crate) fn log(msg: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(home());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(home().join("phoxis.log")) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(f, "{now} {msg}");
    }
}

/// Unix time in ms when phoxis.dll loaded (about when Discord started).
pub(crate) fn started_at() -> u128 {
    static T: OnceLock<u128> = OnceLock::new();
    *T.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()))
}

// ---- plugins ----

struct Plugin {
    name: &'static str,
    description: &'static str,
    apply: fn(bool),
    /// editable in the plugin's settings popup; stored as `Name.key`
    options: &'static [Opt],
}

pub(crate) struct Opt {
    key: &'static str,
    label: &'static str,
    kind: Kind,
}

pub(crate) enum Kind {
    /// free text; the hint shows greyed inside the empty field
    Text(&'static str),
    /// digits only
    Number(&'static str),
    /// a checkbox, stored as 1/0; the bool is its value before it was ever saved
    Toggle(bool),
    /// a dropdown of (shown label, stored value)
    Choice(&'static [(&'static str, &'static str)]),
    /// a dropdown whose items are found when the settings open (e.g. what is installed)
    ChoiceFn(fn() -> &'static [(&'static str, &'static str)]),
    /// a slider: min, max, step (it sticks to the markers), default, the unit shown after the value
    Slider(f32, f32, f32, f32, &'static str),
    /// a button that runs this
    Action(fn()),
}

pub(crate) const fn opt(key: &'static str, label: &'static str, kind: Kind) -> Opt {
    Opt { key, label, kind }
}

const PLUGINS: &[Plugin] = &[
    Plugin {
        name: "EmojiReplace",
        description: "Apple emoji instead of Twemoji in messages and the picker. Applies after Discord restarts.",
        apply: emoji::apply, options: &[],
    },
    Plugin { name: "SilentTyping", description: "Others don't see \"is typing...\" when you type.", apply: silent_typing, options: &[] },
    Plugin {
        name: "CustomIdle",
        description: "Shows you as Idle after the time you choose without input, instead of Discord's 10 minutes. It can also be never.",
        apply: custom_idle,
        options: &[opt("minutes", "Idle after\nHow long without mouse or keyboard input before you show as Idle. 0 never goes idle", Kind::Slider(0.0, 60.0, 5.0, 10.0, " min"))],
    },
    Plugin {
        name: "IgnoreActivities",
        description: "Hides activities from your status, by type or by name. Your custom status always stays.",
        apply: no_op,
        options: &[
            opt("playing", "Hide Playing (games)", Kind::Toggle(true)),
            opt("streaming", "Hide Streaming", Kind::Toggle(false)),
            opt("listening", "Hide Listening to", Kind::Toggle(false)),
            opt("watching", "Hide Watching", Kind::Toggle(false)),
            opt("competing", "Hide Competing in", Kind::Toggle(false)),
            opt("names", "Hide by name\nActivities with these names are hidden whatever their type, separated by commas", Kind::Text("e.g. Minecraft, Roblox")),
        ],
    },
    Plugin {
        name: "DoubleClickToReply",
        description: "Double-click a message to reply to it, or to edit it if it's yours.",
        apply: no_op,
        options: &[
            opt("editOwn", "Edit your own messages\nDouble-clicking your own message edits it; turn off to reply to it instead", Kind::Toggle(true)),
            opt("label", "Reply button name\nOnly if your Discord isn't in English or Finnish", Kind::Text("e.g. Antworten")),
            opt("editLabel", "Edit button name\nOnly if your Discord isn't in English or Finnish", Kind::Text("e.g. Bearbeiten")),
        ],
    },
    Plugin {
        name: "MessageLogger",
        description: "Temporarily logs deleted and edited messages: deleted ones stay in red, edits keep their old text.",
        apply: no_op,
        options: &[
            opt("clear", "Clear history\nForgets logged edits and deleted messages and takes them off the screen", Kind::Action(gateway::clear_history)),
            opt("logDeletes", "Log deleted messages", Kind::Toggle(true)),
            opt("logEdits", "Log edited messages", Kind::Toggle(true)),
            opt("historyPosition", "Edit history\nWhere the old versions of an edited message go", Kind::Choice(&[("Above the message, oldest first", "above"), ("Below the message, newest first", "below")])),
            opt("keepAfterRestart", "Keep after restart\nShow edit history from before Discord restarted. Off: a restart starts it fresh", Kind::Toggle(false)),
            opt("ignoreSelf", "Ignore yourself\nDon't log your own deleted and edited messages", Kind::Toggle(false)),
            opt("ignoreBots", "Ignore bots\nDon't log messages from bots", Kind::Toggle(false)),
            opt("ignoreWebhooks", "Ignore webhooks\nDon't log messages from webhooks", Kind::Toggle(false)),
            opt("ignoreUsers", "Ignore users\nUser IDs, separated by commas", Kind::Text("e.g. 123456789012345678, 234567890123456789")),
            opt("ignoreChannels", "Ignore channels\nChannel IDs, separated by commas (right-click a channel > Copy Channel ID)", Kind::Text("e.g. 123456789012345678")),
            opt("ignoreGuilds", "Ignore servers\nServer IDs, separated by commas (right-click a server > Copy Server ID)", Kind::Text("e.g. 123456789012345678")),
        ],
    },
    Plugin {
        name: "RelationshipNotifier",
        description: "Notifies you when a friend removes you, or you are removed from a server or group DM (also while Discord was closed).",
        apply: no_op, options: &[
            opt("test", "Test notification\nShows what a removal notice looks like", Kind::Action(test_notice)),
            opt("classic", "Classic window\nShow notices in a separate window, as before, instead of inside Discord", Kind::Toggle(false)),
        ],
    },
    Plugin {
        name: "TypingTweaks",
        description: "Shows who is typing by name even when more than three people are typing.",
        apply: typing_tweaks, options: &[],
    },
    Plugin {
        name: "VcNarrator",
        description: "Reads out who joins, leaves or moves in your voice channel, and your own mute and deafen.",
        apply: no_op,
        options: &[
            opt("voice", "Voice\nEvery voice installed in Windows, including the OneCore (Narrator) voices. Add more in Windows Settings > Time & language > Speech", Kind::ChoiceFn(vcnarrator::voices)),
            opt("volume", "Volume\nHow loud the announcements are", Kind::Slider(0.0, 1.0, 0.05, 1.0, "")),
            opt("rate", "Speed\nHow fast the voice talks, 1× is normal", Kind::Slider(0.5, 3.0, 0.1, 1.0, "×")),
            opt("sayOwnName", "Say your own name\nSay your name when it's you who joins or leaves, instead of \"You\"", Kind::Toggle(false)),
            opt("latinOnly", "Latin letters only\nLeave out emoji and other symbols from names, so the voice doesn't spell them out", Kind::Toggle(false)),
            opt("announceJoins", "Announce joins", Kind::Toggle(true)),
            opt("announceLeaves", "Announce leaves", Kind::Toggle(true)),
            opt("announceMoves", "Announce moves", Kind::Toggle(true)),
            opt("announceMutes", "Announce mute and unmute\nYours, for now", Kind::Toggle(true)),
            opt("announceDeafens", "Announce deafen and undeafen\nYours, for now", Kind::Toggle(true)),
            opt("joinMessage", "Join message\nPlaceholders: {{USER}}, {{DISPLAY_NAME}}, {{NICKNAME}}, {{CHANNEL}}. Empty = say nothing", Kind::Text("{{USER}} joined")),
            opt("playJoin", "Play join example", Kind::Action(vcnarrator::example_join)),
            opt("leaveMessage", "Leave message", Kind::Text("{{USER}} left")),
            opt("playLeave", "Play leave example", Kind::Action(vcnarrator::example_leave)),
            opt("moveMessage", "Move message", Kind::Text("{{USER}} moved to {{CHANNEL}}")),
            opt("playMove", "Play move example", Kind::Action(vcnarrator::example_move)),
            opt("muteMessage", "Mute message\nOnly for yourself for now", Kind::Text("{{USER}} muted")),
            opt("playMute", "Play mute example", Kind::Action(vcnarrator::example_mute)),
            opt("unmuteMessage", "Unmute message\nOnly for yourself for now", Kind::Text("{{USER}} unmuted")),
            opt("playUnmute", "Play unmute example", Kind::Action(vcnarrator::example_unmute)),
            opt("deafenMessage", "Deafen message\nOnly for yourself for now", Kind::Text("{{USER}} deafened")),
            opt("playDeafen", "Play deafen example", Kind::Action(vcnarrator::example_deafen)),
            opt("undeafenMessage", "Undeafen message\nOnly for yourself for now", Kind::Text("{{USER}} undeafened")),
            opt("playUndeafen", "Play undeafen example", Kind::Action(vcnarrator::example_undeafen)),
        ],
    },
    Plugin {
        name: "MediaPlayer",
        description: "Shows what's playing above your user panel with its controls: Cider, Spotify or any app Windows sees playing.",
        apply: popup::player::apply,
        options: popup::player::OPTIONS,
    },
    Plugin {
        name: "GameActivityToggle",
        description: "Adds a button next to mute and deafen that hides or shows your game activity.",
        apply: gameactivity::apply, options: &[],
    },
    Plugin {
        name: "FakeNitro",
        description: "Send emoji and stickers you can\'t use as image links, see such links as the real thing, and use every Go Live quality, color theme and app icon.",
        apply: fakenitro::apply,
        options: fakenitro::OPTIONS,
    },
    Plugin {
        name: "NoTrack",
        description: "Blocks Discord's analytics, metrics and Sentry crash reports. Crash reports are blocked from the next start.",
        apply: notrack::apply,
        options: &[opt("allowBadgeTracking", "Allow badge tracking\nStill send the events needed for badges to track your progress (hours played, hours streamed)", Kind::Toggle(true))],
    },
    Plugin {
        name: "BlockUpdates",
        description: "Stops Discord from updating: no update arrow, and nothing gets installed when you restart. Turn it off to let Discord update again.",
        apply: blockupdates::apply,
        options: &[],
    },
    Plugin {
        name: "AlwaysTrust",
        description: "Removes the annoying untrusted domain and suspicious file popup.",
        apply: notrack::always_trust,
        options: &[],
    },
    Plugin {
        name: "DisableCallIdle",
        description: "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.",
        apply: voice::call_idle,
        options: &[],
    },
    Plugin {
        name: "VolumeBooster",
        description: "Allows you to set the user and stream volume above the default maximum.",
        apply: voice::volume,
        options: &[opt("max", "Maximum volume\nHow far the user volume and stream volume sliders go", Kind::Slider(200.0, 1000.0, 100.0, 400.0, "%"))],
    },
    Plugin {
        name: "CustomRPC",
        description: "Shows a custom activity on your profile.",
        apply: rpc::apply,
        options: &[
            opt("type", "Activity type", Kind::Choice(&[("Playing", "0"), ("Listening to", "2"), ("Watching", "3"), ("Competing in", "5")])),
            opt("name", "Name\nThe activity's title: \"Playing ...\"", Kind::Text("e.g. Phoxis")),
            opt("details", "Details\nThe first line under the name", Kind::Text("e.g. Making plugins")),
            opt("state", "State\nThe second line", Kind::Text("e.g. In the code")),
            opt("largeImage", "Image\nA link to a picture shown beside the activity", Kind::Text("https://...")),
            opt("largeText", "Image tooltip\nShown when someone hovers the image", Kind::Text("e.g. Phoxis")),
            opt("elapsed", "Show elapsed time\nCounts up from when Discord started", Kind::Toggle(false)),
            opt("appId", "Application ID\nOnly if you made your own app in the Discord Developer Portal (its images can then be used)", Kind::Text("Optional")),
        ],
    },
];

/// Discord's idle clock is a task that loads its limit (10 minutes) every time it wakes up and compares it with the time
/// since your last input: once for input it was told about, once for the input it asks Windows for. CustomIdle loads its
/// own number in both places instead, so Discord itself goes idle at the chosen minute.
fn custom_idle(on: bool) {
    // each place: the two instructions there (8 bytes), and what a stub runs instead: `mov esi/edi, ms` and the other one
    const PLACES: [(F, [u8; 8], [u8; 10], usize); 2] = [
        (F::IdleLimit, [0x48, 0x8b, 0x70, 0x20, 0x4c, 0x8b, 0x70, 0x48], [0xbe, 0, 0, 0, 0, 0x4c, 0x8b, 0x70, 0x48, 0xc3], 1),
        (F::IdleLimitPoll, [0x4c, 0x8b, 0x68, 0x08, 0x48, 0x8b, 0x78, 0x20], [0x4c, 0x8b, 0x68, 0x08, 0xbf, 0, 0, 0, 0, 0xc3], 5),
    ];
    static STUBS: OnceLock<Option<usize>> = OnceLock::new();
    if off(F::IdleLimit) == 0 {
        return;
    }
    let Some(stubs) = *STUBS.get_or_init(|| unsafe { fakenitro::near_page() }.map(|p| p as usize)) else {
        return log("CustomIdle: no memory near Discord's code; off");
    };
    let ms = idle_minutes().map_or(0x7fff_ffff, |m| (m * 60_000).min(0x7fff_ffff)) as u32; // never: ~24 days
    for (n, (place, original, mut code, number)) in PLACES.into_iter().enumerate() {
        let (site, stub) = (at(place), stubs + 32 * n);
        code[number..number + 4].copy_from_slice(&ms.to_le_bytes());
        let mut call = [0xe8, 0, 0, 0, 0, 0x0f, 0x1f, 0]; // call stub; nop
        call[1..5].copy_from_slice(&((stub as i64 - (site as i64 + 5)) as i32).to_le_bytes());
        unsafe {
            let now = *(site as *const [u8; 8]);
            if now != original && now != call {
                log("CustomIdle: the idle clock changed; left alone");
                return;
            }
            std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len());
            write_mem(site, if on { &call } else { &original });
        }
    }
}

/// The typing indicator names 1-3 typers and says "Several people are typing..." above that (`cmp rax, 3` on
/// count - 1). Raising the limit makes it name the first three people instead; the formatter already handles that.
fn typing_tweaks(on: bool) {
    unsafe { write_mem(at(F::TypingNames) + 3, &[if on { 0x7f } else { 3 }]) }
}

/// None means never.
pub(crate) fn idle_minutes() -> Option<u64> {
    match option("CustomIdle.minutes").and_then(|m| m.trim().parse::<u64>().ok()).unwrap_or(10) {
        0 => None,
        m => Some(m),
    }
}

/// Option<Length> holding pixels.
pub(crate) fn px(v: f32) -> u64 {
    (v.to_bits() as u64) << 32
}

/// Discord's allocator: alloc(size, align), null on failure.
pub(crate) fn alloc_fn() -> usize {
    at(F::Alloc)
}

/// Index of one of Discord's icons by name. Its icon enum's names are a space-separated list in .rdata that starts
/// with a junk word (index 0) followed by "Accessibility"; the indexes shift between Discord builds.
pub(crate) fn icon(name: &str) -> u16 {
    static LIST: OnceLock<Vec<&'static [u8]>> = OnceLock::new();
    let list = LIST.get_or_init(|| unsafe {
        let Some((a, n)) = section(b".rdata\0\0") else { return Vec::new() };
        let data = std::slice::from_raw_parts(a as *const u8, n);
        let key = b" Accessibility Achievements ";
        let Some(i) = data.windows(key.len()).position(|w| w == key) else { return Vec::new() };
        let end = data[i + 1..].iter().position(|&c| c == 0).map_or(data.len(), |e| i + 1 + e);
        std::iter::once(&b""[..]).chain(data[i + 1..end].split(|&c| c == b' ')).collect()
    });
    list.iter().position(|w| *w == name.as_bytes()).unwrap_or(u16::MAX as usize) as u16 // u16::MAX: no icon
}

#[repr(C)]
struct ClickVtable {
    drop: usize,
    size: usize,
    align: usize,
    call: [extern "C" fn(*const Handler, *mut c_void, *mut c_void, *mut c_void); 3], // call_once, call_mut, call
}
static CLICK_VTABLE: ClickVtable = ClickVtable { drop: 0, size: 8, align: 8, call: [on_button; 3] };

extern "C" fn on_button(h: *const Handler, _event: *mut c_void, window: *mut c_void, cx: *mut c_void) {
    unsafe { (*h)(window, cx) }
}

/// Button::on_click with our own closure: an Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)> holding the handler as
/// (box, vtable). Discord's own on_click is generic, so its closure layout changes between builds.
/// The button must be fresh from Button::new (no closure yet to drop).
pub(crate) unsafe fn on_click_of(button: *mut u8, h: Handler) {
    click_at(button.add(off(F::ButtonClick)), h)
}

/// Stores `h` as an Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)> in a (box, vtable) slot pair that holds none yet.
pub(crate) unsafe fn click_at(slot: *mut u8, h: Handler) {
    let alloc: extern "C" fn(usize, usize) -> *mut usize = std::mem::transmute(alloc_fn());
    let rc = alloc(0x18, 8); // strong, weak, handler
    if rc.is_null() {
        return;
    }
    *rc = 1;
    *rc.add(1) = 1;
    *rc.add(2) = h as usize;
    *(slot as *mut *mut usize) = rc;
    *(slot.add(8) as *mut *const ClickVtable) = &CLICK_VTABLE;
}

/// The vtable of a Box<dyn FnOnce> without captured data: drop (none), size 0, align 1, call_once.
#[repr(C)]
pub(crate) struct FnOnceVtable {
    pub drop: usize,
    pub size: usize,
    pub align: usize,
    /// call_once(data, &bounds, window, app); paint gets a () more, which takes no register
    pub call: extern "C" fn(*mut u8, *const [f32; 4], *mut c_void, *mut c_void),
}

extern "C" fn no_paint(_: *mut u8, _: *const [f32; 4], _: *mut c_void, _: *mut c_void) {}
static NO_PAINT: FnOnceVtable = FnOnceVtable { drop: 0, size: 0, align: 1, call: no_paint };

/// A click handler that does nothing: for buttons whose click closure is replaced by `click_id_at`.
pub(crate) extern "C" fn no_click(_: *mut c_void, _: *mut c_void) {}

#[repr(C)]
struct IdClickVtable {
    drop: usize,
    size: usize,
    align: usize,
    call: [extern "C" fn(*const u64, *mut c_void, *mut c_void, *mut c_void); 3],
}
static ID_CLICK_VTABLE: IdClickVtable = IdClickVtable { drop: 0, size: 8, align: 8, call: [on_id_click; 3] };

extern "C" fn on_id_click(id: *const u64, _event: *mut c_void, _window: *mut c_void, _cx: *mut c_void) {
    native::click(unsafe { *id });
}

/// Makes a button from `Ui::button` call native::click with `id`: its Rc box is ours (see `click_at`), so it is
/// reused to carry the id.
pub(crate) unsafe fn click_id_at(button: *mut u8, id: u64) {
    let slot = button.add(off(F::ButtonClick));
    let rc = *(slot as *const *mut u64);
    if rc.is_null() {
        return;
    }
    *rc.add(2) = id;
    *(slot.add(8) as *mut *const IdClickVtable) = &ID_CLICK_VTABLE;
}

/// A button's look: Primary, Secondary, CriticalPrimary, CriticalSecondary, Active, OverlayPrimary, OverlaySecondary,
/// Expressive, IconOnly, ColorMix (transparent).
pub(crate) unsafe fn set_variant(button: *mut u8, v: u8) {
    *button.add(off(F::ButtonVariant)) = v;
}

fn test_notice() {
    notify::show("Friend removed", "Example is no longer on your friends list.");
}

/// For plugins that only check `enabled()` where they act (gateway hooks).
fn no_op(_: bool) {}


pub(crate) unsafe fn write_mem(addr: usize, bytes: &[u8]) {
    // a feature the installer didn't find in this Discord has rva 0, so its address is the exe's header: skip it
    if host().is_some_and(|h| (h.base..h.base + 0x1000).contains(&addr)) {
        return;
    }
    let mut old = 0;
    VirtualProtect(addr as *mut c_void, bytes.len(), 0x40, &mut old);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
    VirtualProtect(addr as *mut c_void, bytes.len(), old, &mut old);
}

/// Phoenix formats the typing request from "/channels/{id}/typing". "/typinG" is a route that doesn't exist,
/// so the API answers 404 and nobody is told. The template is read for every request, so this works live.
fn silent_typing(on: bool) {
    unsafe { write_mem(at(F::TypingRoute) + 6, if on { b"G" } else { b"g" }) }
}

// ---- GPUI building blocks (Discord functions; Rust ABI matches Win64 for these signatures) ----

#[repr(C, align(16))]
struct Buf([u8; 0x1000]);

/// Scratch space for one page render. Values are moved between buffers by Discord's functions; a buffer whose value
/// was moved out is never read again, so freeing the buffers afterwards drops nothing of Discord's.
struct Ui(Vec<Box<Buf>>);

type Out = *mut u8;
pub(crate) type Handler = extern "C" fn(*mut c_void, *mut c_void);

macro_rules! call {
    ($f:expr, fn($($t:ty),*) $(-> $r:ty)?, $($a:expr),*) => {{
        let f: extern "C" fn($($t),*) $(-> $r)? = std::mem::transmute(at($f));
        f($($a),*)
    }};
}

impl Ui {
    fn buf(&mut self) -> Out {
        self.0.push(Box::new(Buf([0; 0x1000])));
        self.0.last_mut().unwrap().0.as_mut_ptr()
    }
    fn map(&mut self, f: F, src: Out) -> Out {
        let o = self.buf();
        unsafe { call!(f, fn(Out, Out), o, src) };
        o
    }
    fn map2(&mut self, f: F, a: Out, b: Out) -> Out {
        let o = self.buf();
        unsafe { call!(f, fn(Out, Out, Out), o, a, b) };
        o
    }
    fn text(&mut self, s: &'static str) -> Out {
        let o = self.buf();
        unsafe { call!(F::Plain, fn(Out, *const u8, usize), o, s.as_ptr(), s.len()) };
        o
    }
    fn button(&mut self, id: &'static str, label: &'static str, primary: bool, on_click: Handler) -> Out {
        let label = self.text(label);
        let b = self.buf();
        unsafe {
            call!(F::Button, fn(Out, *const u8, usize, Out), b, id.as_ptr(), id.len(), label);
            set_variant(b, primary as u8 ^ 1);
            on_click_of(b, on_click);
        }
        b
    }
    /// A button showing one of Discord's icons (by name, see `icon`).
    fn icon_button(&mut self, id: &'static str, name: &str, on_click: Handler) -> Out {
        let label = self.text(if name == ICON_INFO { "Info" } else { "Settings" });
        let b = self.buf();
        unsafe {
            call!(F::Button, fn(Out, *const u8, usize, Out), b, id.as_ptr(), id.len(), label);
            set_variant(b, 8);
            *(b.add(off(F::ButtonIcon)) as *mut u16) = icon(name);
            *b.add(off(F::ButtonIconOnly)) = 1; // icon only: the label is just the accessible name (as Discord's icon buttons do)
            on_click_of(b, on_click);
        }
        b
    }
    /// A settings row (title, subtitle, button) as an element.
    fn row(&mut self, title: &'static str, subtitle: &'static str, button: Out) -> Out {
        let (t, s) = (self.text(title), self.text(subtitle));
        let text = self.map2(F::TextCol, t, s);
        let row = self.flex(false, 16.0);
        unsafe {
            let st = self.style(text);
            for o in [0xf0, 0xf8] {
                *(st.add(o) as *mut u64) = 0x3f80_0000_0000_0001; // flex_grow and flex_shrink: 1
            }
            *(st.add(0x238) as *mut u64) = 2; // flex_basis: 0%
            *(st.add(0x1f8) as *mut u64) = px(0.0); // min width
            let st = self.style(row);
            *st.add(0x279) = 4; // align_items: Center
            *st.add(0x27c) = 6; // justify_content: SpaceBetween
            for k in 0..4 {
                *(st.add(0x198 + 8 * k) as *mut u64) = px(12.0);
            }
            for o in [0x220, 0x230] {
                *(st.add(o) as *mut u64) = px(-12.0); // side margins: the text lines up with the page's heading
            }
            *(st.add(0x200) as *mut u64) = px(48.0); // min height
        }
        let row = self.map2(F::ChildDiv, row, text);
        let row = self.map2(F::ChildButton, row, button);
        self.map(F::AnyEl, row)
    }
    /// Discord's leyline Switch as an element; flipping it calls `on_switch` with `slot`.
    fn switch(&mut self, id: &'static str, checked: bool, slot: usize) -> Out {
        let sw = self.buf();
        let data = self.buf();
        let with_click = self.buf();
        let el = self.buf();
        unsafe {
            call!(F::SwitchNew, fn(Out, *const u8, usize, u8), sw, id.as_ptr(), id.len(), checked as u8);
            *(data as *mut usize) = slot;
            call!(F::SwitchOnClick, fn(Out, Out, Out), with_click, sw, data);
            // on_click boxed our 24 bytes in an Rc<dyn Fn(&bool, &mut Window, &mut App)>; point it at our vtable
            *(with_click.add(off(F::SwitchClick) + 8) as *mut *const SwitchVtable) = &SWITCH_VTABLE;
            call!(F::SwitchEl, fn(Out, Out), el, with_click);
        }
        el
    }
    /// An image (GPUI's img) as an element: `path` loads through Discord's asset lookup (see icons::asset), shown
    /// `size` px square with rounded corners.
    fn image(&mut self, path: &'static str, size: f32, radius: f32) -> Out {
        if off(F::ImgAny) == 0 {
            return self.nothing();
        }
        let src = self.buf();
        let img = self.buf();
        let el = self.buf();
        unsafe {
            call!(F::ImageSource, fn(Out, *const u8, usize), src, path.as_ptr(), path.len());
            call!(F::Img, fn(Out, Out), img, src);
            let st = *(img.add(off(F::ImgStyle)) as *const *mut u8); // the image's style, as a div's
            for o in [0x1e8, 0x1f0] {
                *(st.add(o) as *mut u64) = px(size);
            }
            for k in 0..4 {
                *(st.add(0x130 + 8 * k) as *mut u64) = px(radius);
            }
            call!(F::ImgAny, fn(Out, Out), el, img);
        }
        el
    }
    /// An empty element, in place of one this Discord version can't make (its functions weren't found).
    fn nothing(&mut self) -> Out {
        let d = self.flex(false, 0.0);
        self.map(F::AnyEl, d)
    }
    /// GPUI's canvas as an element, filling its parent (absolutely placed): it draws nothing, but `prepaint` is called
    /// with the canvas's bounds (window coordinates, logical pixels) every frame it is drawn.
    fn canvas(&mut self, prepaint: &'static FnOnceVtable) -> Out {
        self.canvas_with(prepaint, 1)
    }
    /// `canvas` whose prepaint closure gets `data` (allocated with Discord's allocator, which frees it after the call;
    /// 1 for none).
    fn canvas_with(&mut self, prepaint: &'static FnOnceVtable, data: usize) -> Out {
        if off(F::CanvasAny) == 0 {
            return self.nothing();
        }
        let c = self.buf();
        let el = self.buf();
        unsafe {
            call!(F::StyleDefault, fn(Out), c); // Canvas<()>: its StyleRefinement first (0x280 bytes)
            *c.add(0x275) = 1; // position: Absolute
            for k in 0..4 {
                *(c.add(0x1c8 + 8 * k) as *mut u64) = px(0.0); // inset 0
            }
            for o in [0x1e8, 0x1f0] {
                *(c.add(o) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2; // 100%
            }
            // then the prepaint and paint closures, Box<dyn FnOnce>: (data, vtable); no captured data (dangling 1)
            *(c.add(0x280) as *mut [usize; 2]) = [data, prepaint as *const FnOnceVtable as usize];
            *(c.add(0x290) as *mut [usize; 2]) = [1, &NO_PAINT as *const FnOnceVtable as usize];
            call!(F::CanvasAny, fn(Out, Out), el, c);
        }
        el
    }
    /// `el` painted after everything else in the window (on top of it), where it is laid out: GPUI's deferred, with a
    /// priority: higher ones paint later (above lower ones).
    fn deferred_with(&mut self, el: Out, priority: usize) -> Out {
        if off(F::DeferredAny) == 0 {
            return el;
        }
        let d = self.buf();
        let out = self.buf();
        unsafe {
            std::ptr::copy_nonoverlapping(el, d, 0x20); // Deferred { child: AnyElement, priority }
            *(d.add(0x20) as *mut usize) = priority;
            call!(F::DeferredAny, fn(Out, Out), out, d);
        }
        out
    }
    /// `el` pinned at a point of the window (logical px), by its `corner` (0 top left, 1 top right, 2 bottom left,
    /// 3 bottom right): GPUI's anchored, which places it at paint time, so scrolling doesn't move it.
    fn anchored(&mut self, el: Out, at: [f32; 2], corner: u8) -> Out {
        if off(F::AnchoredAny) == 0 {
            return el;
        }
        let a = self.buf();
        let out = self.buf();
        unsafe {
            call!(F::Anchored, fn(Out), a);
            *a.add(0x48) = 1; // anchor_position: Some
            *(a.add(0x4c) as *mut [f32; 2]) = at;
            *a.add(0x7c) = corner;
            *(a.add(0x5c) as *mut u32) = 0; // fit: snap to the window
            call!(F::AnchoredChild, fn(Out, Out), a, el);
            call!(F::AnchoredAny, fn(Out, Out), out, a);
        }
        out
    }
    /// The div with `el` (any element) added as its last child.
    fn child_any(&mut self, d: Out, el: Out) -> Out {
        self.child_el(d, el);
        d
    }
    /// Adds an element (a switch, another div made into an element) as the div's child.
    fn child_el(&mut self, d: Out, el: Out) {
        unsafe { call!(F::ChildEl, fn(Out, Out), d, el) };
    }
    /// The div's style (GPUI StyleRefinement), to set what Discord's own setters don't reach. Offsets are from
    /// Phoenix's `impl Debug for StyleRefinement`: corner_radii 0x130, background 0x150, padding 0x198, gap 0x1b8,
    /// size 0x1e8, flex_wrap 0x276, flex_direction 0x278, align_items 0x279, justify_content 0x27c.
    fn style(&mut self, d: Out) -> *mut u8 {
        unsafe { call!(F::StyleOf, fn(Out) -> *mut u8, d) }
    }
    /// A flex div: row or column, with a gap.
    fn flex(&mut self, column: bool, gap: f32) -> Out {
        #[repr(C)]
        struct Location(*const u8, usize, u32, u32); // core::panic::Location
        unsafe impl Sync for Location {}
        static HERE: Location = Location(b"phoxis\0".as_ptr(), 6, 1, 1);
        let d = self.buf();
        unsafe {
            call!(F::Div, fn(Out, *const Location), d, &HERE);
            let st = self.style(d);
            *st.add(0x277) = 1; // display: Flex
            *st.add(0x278) = column as u8;
            for o in [0x1b8, 0x1c0] {
                *(st.add(o) as *mut u64) = px(gap);
            }
        }
        d
    }
    /// Card look: a translucent grey panel (lighter on dark themes, darker on light ones), rounded, padded.
    fn card(&mut self, d: Out, width: f32) {
        unsafe {
            let st = self.style(d);
            let bg = st.add(0x150); // Background { tag: Solid, color_space, solid: Hsla, gradient... } (0x48 bytes)
            std::ptr::write_bytes(bg, 0, 0x48);
            *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.1];
            for k in 0..4 {
                *(st.add(0x130 + 8 * k) as *mut u64) = px(8.0); // Some(Pixels(8))
            }
            for (o, v) in [(0x198, 10.0), (0x1a0, 12.0), (0x1a8, 12.0), (0x1b0, 14.0)] {
                *(st.add(o) as *mut u64) = px(v);
            }
            *(st.add(0x1e8) as *mut u64) = (width.to_bits() as u64) << 32 | 2; // width: a fraction of the parent
        }
    }
    /// A plugin card: name, settings/info button and switch on top, the description under them.
    fn plugin_card(&mut self, title: &'static str, subtitle: &'static str, button: Out, switch: Out) -> Out {
        let card = self.flex(true, 2.0);
        self.card(card, 0.485);
        let head = self.flex(false, 8.0);
        unsafe {
            let st = self.style(head);
            *st.add(0x279) = 4; // align_items: Center
            *st.add(0x27c) = 6; // justify_content: SpaceBetween
        }
        let (t, e) = (self.text(title), self.text(""));
        let name = self.map2(F::TextCol, t, e);
        // the column keeps an (empty) subtitle line under the name: one line high, the name centres on the row
        unsafe { *(self.style(name).add(0x1f0) as *mut u64) = px(20.0) };
        let head = self.map2(F::ChildDiv, head, name);
        let controls = self.flex(false, 2.0);
        unsafe { *self.style(controls).add(0x279) = 4 };
        // the icon button draws its icon a little above its middle; a top pad lines it up with the switch
        let holder = self.flex(false, 0.0);
        unsafe {
            let st = self.style(holder);
            *(st.add(0x198) as *mut u64) = px(2.0);
            *(st.add(0x220) as *mut u64) = px(-12.0); // margin-right: the button's own padding leaves a wide gap
        }
        let holder = self.map2(F::ChildButton, holder, button);
        let controls = self.map2(F::ChildDiv, controls, holder);
        self.child_el(controls, switch);
        let head = self.map2(F::ChildDiv, head, controls);
        let card = self.map2(F::ChildDiv, card, head);
        let d = self.text(subtitle);
        let d = self.map(F::Body, d);
        self.map2(F::ChildText, card, d)
    }
    /// Small section label ("FILTERS", "PLUGINS").
    fn label(&mut self, text: &'static str) -> Out {
        let d = self.flex(false, 0.0);
        let t = self.text(text);
        let t = self.map(F::Body, t);
        let d = self.map2(F::ChildText, d, t);
        self.map(F::AnyEl, d)
    }
    /// A page as Discord's own settings pages look: heading, description, then the rows.
    fn page(&mut self, out: Out, title: &'static str, description: &'static str, rows: Vec<Out>) {
        let header = self.flex(true, 4.0);
        unsafe { *(self.style(header).add(0x1a8) as *mut u64) = px(20.0) }; // padding under it
        let h = self.text(title);
        let h = self.map(F::Heading, h);
        let header = self.map2(F::ChildText, header, h);
        let t = self.text(description);
        let t = self.map(F::Body, t);
        let header = self.map2(F::ChildText, header, t);
        let page = self.flex(true, 0.0);
        let page = self.map2(F::ChildDiv, page, header);
        let list = self.flex(true, 8.0);
        for r in rows {
            self.child_el(list, r);
        }
        let page = self.map2(F::ChildDiv, page, list);
        unsafe { call!(F::AnyEl, fn(Out, Out), out, page) };
    }
}

// Discord calls click handlers as `fn(window, app)`; one per plugin slot
macro_rules! edit_handlers {
    ($($i:literal),*) => { const EDIT_HANDLERS: &[Handler] = &[$({ extern "C" fn h(_: *mut c_void, _: *mut c_void) {
        native::OPEN.store($i, Ordering::Relaxed);
        native::redraw();
    } h }),*]; };
}
edit_handlers!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31);

#[repr(C)]
struct SwitchVtable {
    drop: usize,
    size: usize,
    align: usize,
    call: [extern "C" fn(*const usize, u8, *mut c_void, *mut c_void); 3], // call_once, call_mut, call
}
static SWITCH_VTABLE: SwitchVtable = SwitchVtable { drop: 0, size: 0x18, align: 8, call: [on_switch; 3] };

extern "C" fn on_switch(data: *const usize, checked: u8, _window: *mut c_void, _cx: *mut c_void) {
    let slot = unsafe { *data };
    if slot >= native::OPTION_SLOTS {
        let k = slot - native::OPTION_SLOTS;
        return native::option_switch(k / 256, k % 256, checked != 0);
    }
    if let Some(p) = PLUGINS.get(slot) {
        set_enabled(p.name, checked != 0);
        (p.apply)(checked != 0);
        // most plugins switch live, but some only take full effect in a fresh Discord (patched tables, cached UI)
        native::restart_prompt(&format!("Restart Discord to fully apply {} ({}).", p.name, if checked != 0 { "on" } else { "off" }));
    }
}

/// Phoenix's data folder: <install folder>\phoenix, or %LOCALAPPDATA%\<flavour>-PhoenixData in versions before that.
pub(crate) fn data_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?;
    let old = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join(format!("{}-PhoenixData", root.file_name()?.to_string_lossy()));
    Some(if old.is_dir() { old } else { root.join("phoenix") })
}

/// Closes Discord and starts it again once it has exited. Discord's child processes end with it (they are in its job),
/// so the waiting relauncher is created through WMI, outside that job. It also clears Phoenix's boot-state, so a quick
/// restart is not counted as a failed start (repeated ones make Discord fall back to its older client).
pub(crate) fn restart_discord() {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned();
    let boot_state = data_dir().unwrap_or_default().join("boot-state").to_string_lossy().into_owned();
    let q = |s: &str| format!("'{}'", s.replace('\'', "''")); // a PowerShell string literal
    let inner = format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; \
         Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue; \
         Start-Process -FilePath {} -WorkingDirectory {}",
        std::process::id(), q(&boot_state), q(&exe),
        q(&std::path::Path::new(&exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()));
    let utf16: Vec<u8> = inner.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let line = format!("powershell -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}", base64(&utf16));
    let ok = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command",
               "$r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $env:PHOXIS_CMD }; exit $r.ReturnValue"])
        .env("PHOXIS_CMD", line)
        .creation_flags(0x0800_0000)
        .status()
        .map_or(false, |s| s.success());
    if ok {
        std::process::exit(0);
    }
    log("restart: could not start the relauncher");
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { T[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub(crate) fn shell_open(target: &str) {
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), w(target).as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}

extern "C" fn open_github(_: *mut c_void, _: *mut c_void) {
    shell_open(GITHUB);
}

/// Registers the render function that called `phoxis_page` keeps across calls (rbx, rbp, rdi, rsi, r12-r15), saved
/// on entry: GameActivityToggle finds Discord's App through one of them.
pub(crate) static mut CALLER_REGS: [usize; 8] = [0; 8];

/// Called by the stub in Discord's settings page switch for the Phoxis pages; writes the page element to `out`.
/// Saves the caller's preserved registers first (see CALLER_REGS), then runs `page_entry`.
#[no_mangle]
#[unsafe(naked)]
pub extern "C" fn phoxis_page(_out: Out, _page: u8, _window: *mut c_void, _cx: *mut c_void) -> Out {
    core::arch::naked_asm!(
        "lea rax, [rip + {regs}]",
        "mov [rax], rbx", "mov [rax + 8], rbp", "mov [rax + 16], rdi", "mov [rax + 24], rsi",
        "mov [rax + 32], r12", "mov [rax + 40], r13", "mov [rax + 48], r14", "mov [rax + 56], r15",
        "jmp {entry}",
        regs = sym CALLER_REGS,
        entry = sym page_entry,
    )
}

/// The installer found where the user panel's card goes into its host (MediaPlayer draws its card there).
pub(crate) fn host_child_available() -> bool {
    host().is_some_and(|h| h.rva[F::HostChild as usize] != 0)
}

/// Page 201: the user panel's host div gets MediaPlayer's card (when something plays), then the panel's own card.
/// `host` and `card` are the arguments of Discord's `child(out, host, &card)`.
fn panel_host(out: Out, host_div: Out, card: Out) -> Out {
    gameactivity::apply_pending();
    let mut ui = Ui(Vec::with_capacity(64));
    let child = |o: Out, d: Out, e: Out| unsafe { call!(F::HostChild, fn(Out, Out, Out) -> Out, o, d, e) };
    let mut els = vec![];
    {
        // where the host is (for the notices in the window's corner), then the notices and the media player
        els.push(ui.canvas(&native::HOST_BOUNDS));
        let bg = popup::player::panel_hsla();
        els.extend(native::notice_stack(&mut ui, bg));
        els.extend(popup::player::native_card(&mut ui));
        els.extend(gameactivity::tooltip(&mut ui, native::host_bounds_now()));
    }
    let mut host = host_div;
    for el in els {
        let next = ui.buf();
        child(next, host, el);
        host = next;
    }
    child(out, host, card)
}

/// A plugin's "Classic window" option: its old separate window instead of drawing inside Discord.
pub(crate) fn classic(plugin: &str) -> bool {
    option(&format!("{plugin}.classic")).as_deref() == Some("1")
}

extern "C" fn page_entry(out: Out, page: u8, window: *mut c_void, cx: *mut c_void) -> Out {
    if page == 201 {
        return panel_host(out, window as Out, cx as Out);
    }
    if page == gameactivity::PAGE_PANEL {
        return gameactivity::panel_button(out, cx); // the user panel's button row: `out` is the row, the new row is returned
    }
    draw_page(out, page);
    out
}

fn draw_page(out: Out, page: u8) {
    let mut ui = Ui(Vec::with_capacity(128));
    let mut ui_notices = native::page_notices(&mut ui);
    // the Plugins page opens on its list when it is come back to (from another page, or Settings reopened)
    {
        static LAST: Mutex<Option<u8>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        // another page was shown (a click on "Plugins" itself: see dblclick's `nameat`)
        let away = *last != Some(page);
        if away && page != PAGE_PHOXIS && page != PAGE_BACKUP {
            native::OPEN.store(usize::MAX, Ordering::Relaxed);
        }
        *last = Some(page);
    }
    if page == PAGE_PHOXIS {
        let github = ui.button("phoxis-github", "GitHub", false, open_github);
        let mut rows: Vec<Out> = vec![];
        rows.push(ui.row(concat!("Phoxis ", env!("CARGO_PKG_VERSION")), "A client mod for Discord's new desktop app (Phoenix).", github));
        rows.extend(ui_notices.take());
        ui.page(out, "Phoxis", "Turn plugins on and off on the Plugins page. Discord is a trademark of Discord Inc.; Phoxis is not affiliated with it.", rows);
    } else if page == PAGE_BACKUP {
        let import = ui.button("phoxis-import", "Import Settings", true, backup::import);
        let export = ui.button("phoxis-export", "Export Settings", true, backup::export);
        let folder = ui.button("phoxis-folder", "Open Folder", false, backup::open_folder);
        let mut rows: Vec<Out> = vec![];
        rows.extend([
            ui.row("Import Settings", "Warning: importing a settings file overwrites your current settings.", import),
            ui.row("Export Settings", "Saves your plugin settings (which plugins are on, and their options) as a JSON file.", export),
            ui.row("Settings folder", "Opens the folder with settings.json and phoxis.log.", folder),
        ]);
        rows.extend(ui_notices.take());
        ui.page(out, "Backup & Restore", "Import and export your Phoxis settings as a JSON file, to move them to another device or keep them after reinstalling Discord or Phoxis.", rows);
    } else {
        // (switch id, settings button id) per plugin, made once: Discord keeps these as &'static str
        static IDS: OnceLock<Vec<[&'static str; 2]>> = OnceLock::new();
        let leak = |s: String| &*Box::leak(s.into_boxed_str());
        let ids = IDS.get_or_init(|| {
            PLUGINS.iter().map(|p| [leak(format!("phoxis-plugin-{}", p.name)), leak(format!("phoxis-edit-{}", p.name))]).collect()
        });
        let mut rows: Vec<Out> = vec![];
        let open = native::OPEN.load(Ordering::Relaxed);
        if let Some(p) = PLUGINS.get(open) {
            // one plugin's settings, in place of the list
            let sw = ui.switch(ids[open][0], enabled(p.name), open);
            rows.extend(native::settings_rows(&mut ui, open, sw));
            rows.extend(ui_notices.take());
            return ui.page(out, "Plugins", "Plugins change how Discord works. Changes apply right away.", rows);
        }
        // info card
        let info = ui.flex(true, 4.0);
        ui.card(info, 1.0);
        let (t, d) = (ui.text("Plugin management"),
                      ui.text("Press the cog wheel or info icon to get more info on a plugin. Plugins with a cog wheel have settings you can change!"));
        let col = ui.map2(F::TextCol, t, d);
        let info = ui.map2(F::ChildDiv, info, col);
        rows.push(ui.map(F::AnyEl, info));
        // filters: a search field and a Show All / Enabled / Disabled dropdown
        rows.push(ui.label("FILTERS"));
        let filters = ui.flex(false, 8.0);
        unsafe { *ui.style(filters).add(0x279) = 4 }; // align_items: Center
        let field = ui.flex(false, 0.0); // no gap: the text comes in pieces (before / selected / after) while typing
        ui.card(field, 0.0);
        if filterbar::ACTIVE.load(Ordering::Relaxed) {
            unsafe { *(ui.style(field).add(0x150 + 8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.18] }; // focused
        }
        unsafe {
            let st = ui.style(field);
            *st.add(0x279) = 4;
            *(st.add(0x1e8) as *mut u64) = 3; // width: auto
            *(st.add(0xf0) as *mut u64) = 0x3f80_0000_0000_0001; // flex_grow: 1
            for o in [0x198, 0x1a8] {
                *(st.add(o) as *mut u64) = px(10.0);
            }
            *(st.add(0x1b0) as *mut u64) = px(12.0);
            *st.add(0x270) = 2; // overflow: Hidden, so the click target below stays inside the field
            *st.add(0x271) = 2;
        }
        // muted text, with a transparent button (variant ColorMix, label of spaces) laid over the whole field: clicking
        // anywhere in it starts typing
        let field = match filterbar::editing() {
            Some((e, blink)) => native::edit_spans(&mut ui, field, &e, blink),
            None => {
                let t = ui.text(filterbar::shown().0);
                let t = ui.map(F::Body, t);
                ui.map2(F::ChildText, field, t)
            }
        };
        let cover = ui.flex(false, 0.0);
        unsafe {
            let st = ui.style(cover);
            *st.add(0x275) = 1; // position: Absolute
            for k in 0..4 {
                *(st.add(0x1c8 + 8 * k) as *mut u64) = px(0.0); // inset 0
            }
            for o in [0x1e8, 0x1f0] {
                *(st.add(o) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2; // 100% wide and high
            }
        }
        let b = ui.button("phoxis-search", SPACES, false, filterbar::search);
        unsafe { set_variant(b, 9) };
        let cover = ui.map2(F::ChildButton, cover, b);
        let field = ui.map2(F::ChildDiv, field, cover);
        let filters = ui.map2(F::ChildDiv, filters, field);
        let shown = filterbar::FILTER.load(Ordering::Relaxed);
        let drop = ui.button("phoxis-filter", filterbar::FILTERS[shown as usize % 3], false, filterbar::menu);
        unsafe { *(drop.add(off(F::ButtonIcon)) as *mut u16) = icon(ICON_CHEVRON_DOWN) }; // Discord buttons have one icon slot, before the label
        let filters = ui.map2(F::ChildButton, filters, drop);
        rows.push(ui.map(F::AnyEl, filters));
        rows.push(ui.label("PLUGINS"));
        let query = filterbar::query();
        let mut grid = ui.flex(false, 12.0);
        unsafe {
            let st = ui.style(grid);
            *st.add(0x276) = 1; // flex_wrap: Wrap
            *st.add(0x27c) = 6; // justify_content: SpaceBetween
        }
        for (i, (p, ids)) in PLUGINS.iter().zip(ids).enumerate() {
            let on = enabled(p.name);
            if (shown == 1 && !on) || (shown == 2 && on) {
                continue;
            }
            if !query.is_empty() && !p.name.to_lowercase().contains(&query) && !p.description.to_lowercase().contains(&query) {
                continue;
            }
            let gear = ui.icon_button(ids[1], if p.options.is_empty() { ICON_INFO } else { ICON_SETTINGS }, EDIT_HANDLERS[i]);
            let sw = ui.switch(ids[0], on, i);
            let card = ui.plugin_card(p.name, p.description, gear, sw);
            grid = ui.map2(F::ChildDiv, grid, card);
        }
        rows.push(ui.map(F::AnyEl, grid));
        rows.extend(ui_notices.take());
        ui.page(out, "Plugins", "Plugins change how Discord works. Changes apply right away.", rows);
    }
}

#[no_mangle]
pub extern "system" fn DllMain(_: *mut c_void, reason: u32, _: *mut c_void) -> i32 {
    if reason == 1 && host().is_some() {
        gateway::install(&host().unwrap().gateway);
        frames::install(at(F::FrameEncode));
        frames::install_login(at(F::LoginEncodeCall));
        dblclick::start();
        redtext::install(at(F::LineShape));
        if off(F::GlyphLayers) != 0 {
            emojifont::install([at(F::GlyphLayers), at(F::GlyphBounds), at(F::GlyphRaster)]);
        }
        gateway::full_servers(at(F::GuildVersions));
        fakenitro::install(at(F::BodyCopyCall), at(F::BodyCopy));
        gateway::install_edit_text(at(F::EditTextCall), at(F::EditText));
        gateway::install_history(at(F::HistoryLea), at(F::HistoryParse));
        blockupdates::hold();
        relationships::install(at(F::ReadySlot));
        gameactivity::install();
        icons::install();
        popup::player::hook_cursor();
        for p in PLUGINS {
            (p.apply)(enabled(p.name)); // off matters too: EmojiReplace writes the original tables back
        }
    }
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_encodes() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }

    #[test]
    fn settings_round_trip() {
        let mut m = std::collections::BTreeMap::new();
        m.insert("CustomIdle".to_string(), "1".to_string());
        m.insert("CustomIdle.minutes".to_string(), "5".to_string());
        m.insert("CustomRPC.name".to_string(), "a \"b\"".to_string());
        let text = super::settings_json(&m);
        assert!(text.contains("\"enabled\": true"));
        assert_eq!(super::parse_settings(&text).unwrap(), m);
        assert!(super::parse_settings("not json").is_none());
    }
}
