//! FakeNitro, ported from Vencord's plugin:
//! - outgoing: custom emoji and stickers you can't use are sent as image links (hyperlinked by default);
//! - incoming: such links (from you or anyone using FakeNitro) are shown as real emoji and stickers, for you only.
//! Outgoing works on the message JSON right before Phoenix copies it into the request: the installer finds that copy
//! call and we point it at `body_hook` through a jump placed next to Discord's code. Incoming rewrites the
//! MESSAGE_CREATE / MESSAGE_UPDATE payloads (gateway.rs).
//!
//! What you can use, as in Vencord: with Nitro (premium_type > 0) any emoji; without it only non-animated emoji of the
//! server you're in. Stickers: Discord's own stickers always; server stickers with Nitro (premium_type 2) or in their
//! own server. The current server is the one Phoenix last subscribed to (frames.rs), emoji/sticker owners come from
//! READY. Animated (APNG) stickers are sent as a still image (Vencord re-encodes them to GIF).
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::json;

const SIZES: &[(&str, &str)] = &[
    ("16 px", "16"), ("32 px", "32"), ("48 px", "48"), ("56 px", "56"), ("64 px", "64"), ("96 px", "96"),
    ("128 px", "128"), ("160 px", "160"), ("256 px", "256"), ("512 px", "512"), ("1024 px", "1024"),
];

pub const OPTIONS: &[crate::Opt] = &[
    crate::opt("streamQuality", "Every Go Live quality\nAll resolutions and 60 fps, with or without Nitro", crate::Kind::Toggle(true)),
    crate::opt("themes", "Color themes and custom themes\nOnly you see them", crate::Kind::Toggle(true)),
    crate::opt("appIcons", "App icons\nOnly you see them", crate::Kind::Toggle(true)),
    crate::opt("nitro", "Your Nitro", crate::Kind::Choice(&[("From your account", "auto"), ("None", "0"), ("Nitro Basic", "3"), ("Nitro Classic", "1"), ("Nitro", "2")])),
    crate::opt("enableEmojiBypass", "Send emoji you can't use as image links", crate::Kind::Toggle(true)),
    crate::opt("emojiSize", "Emoji size", crate::Kind::Choice(&[("48 px", "48"), ("16 px", "16"), ("32 px", "32"), ("56 px", "56"), ("64 px", "64"), ("96 px", "96"), ("128 px", "128"), ("160 px", "160"), ("256 px", "256"), ("512 px", "512"), ("1024 px", "1024")])),
    crate::opt("transformEmojis", "Show fake emoji links as real emoji", crate::Kind::Toggle(true)),
    crate::opt("enableStickerBypass", "Send stickers you can't use as image links", crate::Kind::Toggle(true)),
    crate::opt("stickerSize", "Sticker size", crate::Kind::Choice(&[("160 px", "160"), ("16 px", "16"), ("32 px", "32"), ("48 px", "48"), ("56 px", "56"), ("64 px", "64"), ("96 px", "96"), ("128 px", "128"), ("256 px", "256"), ("512 px", "512"), ("1024 px", "1024")])),
    crate::opt("transformStickers", "Show fake sticker links as real stickers", crate::Kind::Toggle(true)),
    crate::opt("transformCompoundSentence", "Also transform links inside longer messages", crate::Kind::Toggle(false)),
    crate::opt("useHyperLinks", "Send as hyperlinks (shows the name instead of the link)", crate::Kind::Toggle(true)),
    crate::opt("hyperLinkText", "Hyperlink text", crate::Kind::Text("{{NAME}}")),
];

fn opt(key: &str, default: bool) -> bool {
    crate::option(&format!("FakeNitro.{key}")).map_or(default, |v| v == "1")
}

fn size(key: &str, default: &str) -> String {
    crate::option(&format!("FakeNitro.{key}")).filter(|v| SIZES.iter().any(|s| s.1 == v)).unwrap_or_else(|| default.into())
}

// ---- what we know about you, emoji and stickers ----

#[derive(Default)]
struct Known {
    premium: u8,
    guild: String,                                // the server you're in (last subscribed)
    emojis: HashMap<String, (String, bool, String)>, // id -> (guild, animated, name)
    stickers: HashMap<String, (String, String, u8)>, // id -> (guild, name, format_type)
}

fn known() -> std::sync::MutexGuard<'static, Known> {
    static K: OnceLock<Mutex<Known>> = OnceLock::new();
    K.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Your Nitro tier: from the popup, else from READY (relationships.rs hands it over).
fn premium(k: &Known) -> u8 {
    match crate::option("FakeNitro.nitro").and_then(|n| n.parse().ok()) {
        Some(3) => 1, // Basic: emoji like Nitro, no server stickers
        Some(n) => n,
        None => k.premium,
    }
}

/// READY (if Phoenix ever passes it on): your Nitro tier and every server's emoji and stickers.
pub fn on_ready(j: &str) {
    if let Some(u) = json::object(j, "user") {
        known().premium = json::raw_field(u, "premium_type").and_then(|p| p.parse().ok()).unwrap_or(0);
    }
    for g in json::array_objects(j, "guilds") {
        on_guild(g);
    }
}

/// Messages we sent (by nonce), so their echo tells us your user id.
static NONCES: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn sent_nonce(nonce: &str) -> bool {
    NONCES.lock().map_or(false, |n| n.iter().any(|x| x == nonce))
}

/// One server's emoji and stickers (INITIAL_GUILD, or a READY guild).
pub fn on_guild(g: &str) {
    let Some(gid) = json::str_field(g, "id") else { return };
    let mut k = known();
    for e in json::array_objects(g, "emojis") {
        if let (Some(id), Some(name)) = (json::str_field(e, "id"), json::str_field(e, "name")) {
            let animated = json::raw_field(e, "animated").as_deref() == Some("true");
            k.emojis.insert(id, (gid.clone(), animated, name));
        }
    }
    for s in json::array_objects(g, "stickers") {
        if let (Some(id), Some(name)) = (json::str_field(s, "id"), json::str_field(s, "name")) {
            let format = json::raw_field(s, "format_type").and_then(|f| f.parse().ok()).unwrap_or(1);
            k.stickers.insert(id, (gid.clone(), name, format));
        }
    }
}

/// From an outgoing gateway frame: op 37 (subscriptions keyed by server) or op 14 tell which server you opened.
pub fn on_frame(frame: &str) {
    let Some(d) = json::object(frame, "d") else { return };
    let guild = if frame.starts_with("{\"op\":37,") {
        json::object(d, "subscriptions").and_then(json::first_key)
    } else if frame.starts_with("{\"op\":14,") {
        json::str_field(d, "guild_id")
    } else {
        None
    };
    if let Some(g) = guild {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("FakeNitro: Phoenix reports the server you open"));
        known().guild = g;
    }
}

// ---- Go Live quality, themes and app icons: small code patches ----

/// Patches `len` bytes at `addr` (after checking they still are `expect`), or puts them back.
unsafe fn patch(addr: usize, expect: &[u8], new: &[u8], on: bool, what: &str) {
    let now = std::slice::from_raw_parts(addr as *const u8, expect.len());
    let (from, to) = if on { (expect, new) } else { (new, expect) };
    if now == to {
        return;
    }
    if now != from {
        crate::log(&format!("FakeNitro: {what} changed; left alone"));
        return;
    }
    crate::write_mem(addr, to);
}

/// Turns the call at `site`, a check that returns a bool and does nothing else, into `mov eax, 1`, or puts it back.
unsafe fn say_yes(site: usize, on: bool) {
    const YES: [u8; 5] = [0xb8, 1, 0, 0, 0];
    static CALLS: Mutex<Vec<(usize, [u8; 5])>> = Mutex::new(Vec::new());
    let mut calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    let now = *(site as *const [u8; 5]);
    if on && now[0] == 0xe8 {
        calls.push((site, now));
        crate::write_mem(site, &YES);
    } else if let (false, Some(at)) = (on, calls.iter().position(|c| c.0 == site)) {
        crate::write_mem(site, &calls.remove(at).1);
    }
}

/// Go Live's one "may you stream this quality" check always says yes, so every resolution and 60 fps can be picked and
/// the preset lists (1440p60 first for Smoother video, source for Clearer text) take their best entry.
/// Themes and app icons: Discord lists what your Nitro includes, asking once per feature; those two answers become yes
/// (the theme editor asks once more by itself). The rest of the list, like the upload size, stays what the server allows.
pub fn apply(_: bool) {
    let on = crate::enabled("FakeNitro");
    unsafe {
        // push rsi; push rdi; push rbp; push rbx  ->  mov al, 1; ret
        patch(crate::at(crate::F::StreamAllowed), &[0x56, 0x57, 0x55, 0x53], &[0xb0, 0x01, 0xc3, 0x90], on && opt("streamQuality", true), "the stream quality check");
        for (site, key) in [(crate::F::NitroThemes, "themes"), (crate::F::NitroThemeEditor, "themes"), (crate::F::NitroIcons, "appIcons")] {
            say_yes(crate::at(site), on && opt(key, true));
        }
    }
}

// ---- outgoing ----

fn link(url: &str, name: &str) -> String {
    if opt("useHyperLinks", true) {
        let text = crate::option("FakeNitro.hyperLinkText").filter(|t| !t.is_empty()).unwrap_or_else(|| "{{NAME}}".into());
        format!("[{}]({url})", text.replace("{{NAME}}", name))
    } else {
        url.to_string()
    }
}

/// `<:name:id>` / `<a:name:id>` occurrences: (start, end, animated, name, id).
fn custom_emojis(s: &str) -> Vec<(usize, usize, bool, String, String)> {
    let mut out = vec![];
    let mut i = 0;
    while let Some(p) = s[i..].find('<') {
        let at = i + p;
        let rest = &s[at + 1..];
        let (animated, body) = if let Some(r) = rest.strip_prefix("a:") { (true, r) } else if let Some(r) = rest.strip_prefix(':') { (false, r) } else { i = at + 1; continue };
        if let Some(end) = body.find('>') {
            let inner = &body[..end];
            if let Some((name, id)) = inner.split_once(':') {
                let ok = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
                if ok && (at == 0 || !s[..at].ends_with('\\')) {
                    let stop = at + 1 + (rest.len() - body.len()) + end + 1;
                    out.push((at, stop, animated, name.to_string(), id.to_string()));
                    i = stop;
                    continue;
                }
            }
        }
        i = at + 1;
    }
    out
}

fn spaced(s: &str, at: usize, end: usize, piece: &str) -> String {
    let before = if at == 0 || s[..at].ends_with(char::is_whitespace) { "" } else { " " };
    let after = if end >= s.len() || s[end..].starts_with(char::is_whitespace) { "" } else { " " };
    format!("{before}{piece}{after}")
}

/// The message JSON with unusable emoji and stickers turned into links, or None when nothing changes.
pub fn rewrite_outgoing(body: &str) -> Option<String> {
    if !crate::enabled("FakeNitro") {
        return None;
    }
    let mut content = json::str_field(body, "content").unwrap_or_default();
    let mut changed = false;
    let k = known();
    let premium = premium(&k);
    if opt("enableEmojiBypass", true) {
        let size = size("emojiSize", "48");
        for (at, end, animated, name, id) in custom_emojis(&content).into_iter().rev() {
            let usable = match k.emojis.get(&id) {
                Some((guild, anim, _)) => premium > 0 || (!*anim && *guild == k.guild),
                None => premium > 0,
            };
            if usable {
                continue;
            }
            let ext = if animated { "gif" } else { "webp" };
            let url = format!("https://cdn.discordapp.com/emojis/{id}.{ext}?size={size}&name={name}&lossless=true{}", if animated { "&animated=true" } else { "" });
            let piece = spaced(&content, at, end, &link(&url, &name));
            content.replace_range(at..end, &piece);
            changed = true;
        }
    }
    let mut body = body.to_string();
    if opt("enableStickerBypass", true) {
        let ids: Vec<String> = json::field_array_strings(&body, "sticker_ids");
        if let Some(id) = ids.first() {
            if let Some((guild, name, format)) = k.stickers.get(id) {
                if !(premium == 2 || *guild == k.guild) {
                    let ext = if *format == 4 { "gif" } else { "png" };
                    let url = format!("https://media.discordapp.net/stickers/{id}.{ext}?size={}&name={name}&lossless=true", size("stickerSize", "160"));
                    let sep = if content.is_empty() || content.ends_with(char::is_whitespace) { "" } else { " " };
                    content = format!("{content}{sep}{}", link(&url, name));
                    body = json::with_field(&body, "sticker_ids", "[]");
                    changed = true;
                }
            }
        }
    }
    changed.then(|| json::with_field(&body, "content", &json::quote(&content)))
}

type Copy = extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void;
static COPY: AtomicUsize = AtomicUsize::new(0);

extern "C" fn body_hook(out: *mut c_void, ptr: *const u8, len: usize) -> *mut c_void {
    let copy: Copy = unsafe { std::mem::transmute(COPY.load(Ordering::Relaxed)) };
    let body = unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) }.unwrap_or("");
    if let (Some(nonce), Ok(mut n)) = (json::str_field(body, "nonce"), NONCES.lock()) {
        n.push(nonce);
        if n.len() > 50 {
            n.remove(0);
        }
    }
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 20 {
        crate::log(&format!("body hook: nonce {}, content {}", json::str_field(body, "nonce").is_some(), json::str_field(body, "content").is_some()));
    }
    // MessageLogger's old-version lines never leave with an edit
    let cleaned = json::str_field(body, "content").and_then(|c| crate::gateway::strip_history(&c))
        .map(|c| json::with_field(body, "content", &json::quote(&c)));
    let body = cleaned.as_deref().unwrap_or(body);
    match rewrite_outgoing(body).or(cleaned.clone()) {
        Some(new) => {
            copy(out, new.as_ptr(), new.len()) // copies, so `new` can go afterwards
        }
        None => copy(out, ptr, len),
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut u8;
}

/// `jmp [rip+0]; target` in memory from `near_page`.
pub(crate) unsafe fn near_jump(target: usize) -> Option<usize> {
    let p = near_page()?;
    std::ptr::copy_nonoverlapping(crate::frames::abs_jmp(target).as_ptr(), p, 14);
    Some(p as usize)
}

/// A page of executable memory within reach of a rel32 from Discord's code.
pub(crate) unsafe fn near_page() -> Option<*mut u8> {
    let (sec, size) = crate::section(b".phoxis\0")?;
    let start = (sec + size + 0xffff) & !0xffff;
    for k in 0..0x4000 {
        let p = VirtualAlloc((start + k * 0x10000) as *mut c_void, 0x1000, 0x3000, 0x40);
        if !p.is_null() {
            return Some(p);
        }
    }
    None
}

/// Points the `call copy` in Phoenix's message encoder at `body_hook`.
pub fn install(call_site: usize, copy: usize) {
    unsafe {
        if *(call_site as *const u8) != 0xe8 {
            crate::log("FakeNitro: message encoder changed; sending fake emoji is off");
            return;
        }
        let Some(j) = near_jump(body_hook as *const () as usize) else {
            crate::log("FakeNitro: no memory near Discord's code; sending fake emoji is off");
            return;
        };
        let rel = j as i64 - (call_site as i64 + 5);
        if rel.abs() >= 1 << 31 {
            crate::log("FakeNitro: jump out of reach; sending fake emoji is off");
            return;
        }
        COPY.store(copy, Ordering::Relaxed);
        crate::write_mem(call_site + 1, &(rel as i32).to_le_bytes());
    }
}

// ---- incoming ----

/// The link's URL in "[text](url)", "<url>" or a bare url.
fn url_of(item: &str) -> &str {
    item.find("](").map(|i| item[i + 2..].trim_end_matches(')')).unwrap_or(item)
}

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    url.split_once('?')?.1.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

/// (id, animated) of a fake emoji link.
fn fake_emoji(url: &str) -> Option<(String, bool)> {
    let rest = url.split("/emojis/").nth(1)?;
    let (id, ext) = rest.split('?').next()?.split_once('.')?;
    (id.bytes().all(|b| b.is_ascii_digit()) && ["png", "webp", "gif"].contains(&ext))
        .then(|| (id.to_string(), ext == "gif" || param(url, "animated") == Some("true")))
}

fn fake_sticker(url: &str) -> Option<String> {
    let id = url.split("/stickers/").nth(1)?.split('.').next()?;
    id.bytes().all(|b| b.is_ascii_digit()).then(|| id.to_string())
}

/// A MESSAGE_CREATE / MESSAGE_UPDATE payload with fake emoji/sticker links shown as the real thing, or None.
pub fn rewrite_incoming(j: &str) -> Option<String> {
    if !crate::enabled("FakeNitro") {
        return None;
    }
    let (emojis, stickers) = (opt("transformEmojis", true), opt("transformStickers", true));
    let content = json::str_field(j, "content")?;
    let items: Vec<&str> = content.split_whitespace().collect();
    if items.is_empty() || (items.len() > 1 && !opt("transformCompoundSentence", false) && !items.iter().all(|i| fake_emoji(url_of(i)).is_some())) {
        return None;
    }
    let k = known();
    let mut out = vec![];
    let mut new_stickers = vec![];
    let mut changed = false;
    for item in &items {
        let url = url_of(item);
        if let (true, Some((id, animated))) = (emojis, fake_emoji(url)) {
            let name = k.emojis.get(&id).map(|e| e.2.clone()).or_else(|| param(url, "name").map(str::to_string)).unwrap_or_else(|| "FakeNitroEmoji".into());
            out.push(format!("<{}:{name}:{id}>", if animated { "a" } else { "" }));
            changed = true;
        } else if let (true, Some(id)) = (stickers, fake_sticker(url)) {
            let name = k.stickers.get(&id).map(|s| s.1.clone()).or_else(|| param(url, "name").map(str::to_string)).unwrap_or_else(|| "FakeNitroSticker".into());
            new_stickers.push(format!("{{\"id\":{},\"name\":{},\"format_type\":1}}", json::quote(&id), json::quote(&name)));
            changed = true;
        } else {
            out.push(item.to_string());
        }
    }
    if !changed {
        return None;
    }
    let mut j = json::with_field(j, "content", &json::quote(&out.join(" ")));
    if !new_stickers.is_empty() {
        let mut all: Vec<String> = json::array_objects(&j, "sticker_items").into_iter().map(str::to_string).collect();
        all.extend(new_stickers);
        j = json::with_field(&j, "sticker_items", &format!("[{}]", all.join(",")));
    }
    // the links' image embeds would show the picture a second time
    let embeds: Vec<&str> = json::array_objects(&j, "embeds");
    let kept: Vec<&str> = embeds.into_iter().filter(|e| {
        let url = json::str_field(e, "url").unwrap_or_default();
        fake_emoji(&url).is_none() && fake_sticker(&url).is_none()
    }).collect();
    let kept = format!("[{}]", kept.join(","));
    Some(json::with_field(&j, "embeds", &kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_custom_emojis() {
        let e = custom_emojis("hi <:Aaro:123> and <a:dance:45>! \\<:no:1>");
        assert_eq!(e.iter().map(|x| (x.2, x.3.as_str(), x.4.as_str())).collect::<Vec<_>>(), vec![(false, "Aaro", "123"), (true, "dance", "45")]);
    }

    #[test]
    fn recognises_fake_links() {
        assert_eq!(fake_emoji(url_of("[Aaro](https://cdn.discordapp.com/emojis/123.webp?size=48&name=Aaro&lossless=true)")), Some(("123".into(), false)));
        assert_eq!(fake_sticker("https://media.discordapp.net/stickers/99.png?size=160"), Some("99".into()));
        assert_eq!(param("https://x/y.webp?size=48&name=Aaro", "name"), Some("Aaro"));
    }

    #[test]
    fn says_yes_and_puts_the_call_back() {
        let code = Box::leak(Box::new([0xe8u8, 1, 2, 3, 4, 0x90]));
        let site = code.as_ptr() as usize;
        let now = || unsafe { *(site as *const [u8; 6]) };
        for on in [false, true, true, false, false, true, false] {
            unsafe { say_yes(site, on) };
            assert_eq!(now(), if on { [0xb8, 1, 0, 0, 0, 0x90] } else { [0xe8, 1, 2, 3, 4, 0x90] });
        }
    }
}
