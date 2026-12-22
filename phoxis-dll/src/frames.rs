//! Outgoing gateway frames. Phoenix turns every gateway command into its JSON frame with one function,
//! `encode(out: &mut Vec<u8>, cmd)`. We hook its entry and edit your presence after it runs, in presence frames (op 3)
//! and in the login (op 2, which has it too, so a reconnect during a game would show it): IgnoreActivities removes activities, CustomRPC (without an app id) adds one.
use std::ffi::c_void;

use crate::json;

#[repr(C)]
struct RVec {
    cap: usize,
    ptr: *mut u8,
    len: usize,
}

type Encode = extern "C" fn(*mut RVec, *mut c_void) -> *mut RVec;
static mut ORIGINAL: usize = 0;

#[link(name = "kernel32")]
extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut u8;
}

/// `jmp [rip+0]` followed by the absolute target: 14 bytes.
pub(crate) fn abs_jmp(target: usize) -> [u8; 14] {
    let mut b = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    b[6..].copy_from_slice(&target.to_le_bytes());
    b
}

/// Copies the first `len` (>= 14) bytes of `func` into a trampoline and jumps from `func` to `hook`. The caller must
/// have checked that those bytes are whole instructions without rip-relative operands.
pub unsafe fn hook_prologue(func: usize, hook: usize, len: usize) -> Option<usize> {
    let p = std::slice::from_raw_parts(func as *const u8, len);
    let tramp = VirtualAlloc(std::ptr::null_mut(), 64, 0x3000, 0x40); // commit|reserve, rwx
    if tramp.is_null() {
        return None;
    }
    std::ptr::copy_nonoverlapping(p.as_ptr(), tramp, len);
    std::ptr::copy_nonoverlapping(abs_jmp(func + len).as_ptr(), tramp.add(len), 14);
    let mut patch = abs_jmp(hook).to_vec();
    patch.resize(len, 0x90);
    crate::write_mem(func, &patch);
    Some(tramp as usize)
}

pub fn install(encode: usize) {
    // push rsi; sub rsp, 0x60; mov r8, rdx; mov rsi, rcx; mov rax, [rdx]
    const START: [u8; 14] = [0x56, 0x48, 0x83, 0xec, 0x60, 0x49, 0x89, 0xd0, 0x48, 0x89, 0xce, 0x48, 0x8b, 0x02];
    unsafe {
        let known = *(encode as *const [u8; 14]) == START;
        match known.then(|| hook_prologue(encode, hook as Encode as usize, START.len())).flatten() {
            Some(t) => ORIGINAL = t,
            None => crate::log("frames: encoder prologue changed; IgnoreActivities and CustomRPC names are off"),
        }
    }
}

extern "C" fn hook(out: *mut RVec, cmd: *mut c_void) -> *mut RVec {
    let original: Encode = unsafe { std::mem::transmute(ORIGINAL) };
    let r = original(out, cmd);
    unsafe {
        let frame = text(&*out);
        crate::fakenitro::on_frame(frame);
        if frame.starts_with("{\"op\":3,") {
            edit_presence(&mut *out);
        }
    }
    r
}

unsafe fn text(v: &RVec) -> &str {
    std::str::from_utf8(std::slice::from_raw_parts(v.ptr, v.len)).unwrap_or("")
}

unsafe fn edit_presence(v: &mut RVec) {
    let frame = text(v);
    if let Some(new) = rewrite_presence(frame) {
        let count = |f: &str| presence(f).map_or(0, |(a, b)| json::array_objects(&f[a..b], "activities").len());
        crate::log(&format!("frames: presence with {} activities instead of {}", count(&new), count(frame)));
        set(v, new.as_bytes());
    }
}

/// `encode_login(out, op, &login)`, the login frame's own encoder.
type EncodeLogin = extern "C" fn(*mut RVec, u8, *mut c_void) -> *mut RVec;
static mut LOGIN: usize = 0;

extern "C" fn login_hook(out: *mut RVec, op: u8, login: *mut c_void) -> *mut RVec {
    unsafe {
        let original: EncodeLogin = std::mem::transmute(LOGIN);
        let r = original(out, op, login);
        edit_presence(&mut *out);
        r
    }
}

/// Points the call of the login's encoder at `login_hook`.
pub fn install_login(call: usize) {
    unsafe {
        if *(call as *const u8) != 0xe8 {
            return; // not found; the installer's log says so
        }
        let Some(jump) = crate::fakenitro::near_jump(login_hook as *const () as usize) else {
            return crate::log("frames: no memory near Discord's code; the login's activities stay as they are");
        };
        let next = call as i64 + 5;
        LOGIN = (next + *((call + 1) as *const i32) as i64) as usize;
        crate::write_mem(call + 1, &((jump as i64 - next) as i32).to_le_bytes());
    }
}

/// Replaces the vector's contents: in place when it fits, else in a new buffer from Discord's allocator (Discord
/// frees it later). The old buffer is left alone: it came from Discord's allocator, which phoxis can't free into.
unsafe fn set(v: &mut RVec, bytes: &[u8]) {
    if bytes.len() > v.cap {
        let alloc: extern "C" fn(usize, usize) -> *mut u8 = std::mem::transmute(crate::alloc_fn());
        let p = alloc(bytes.len(), 1); // (size, align)
        if p.is_null() {
            return;
        }
        v.ptr = p;
        v.cap = bytes.len();
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), v.ptr, bytes.len());
    v.len = bytes.len();
}

/// Where a frame's presence object is: `d` of op 3, `d.presence` of the login (op 2).
fn presence(frame: &str) -> Option<(usize, usize)> {
    let (d0, d1) = json::field_span(frame, "d")?;
    if !frame.starts_with("{\"op\":2,") {
        return Some((d0, d1));
    }
    json::field_span(&frame[d0..d1], "presence").map(|(a, b)| (d0 + a, d0 + b))
}

/// Whether IgnoreActivities hides the activity. Types: 0 playing, 1 streaming, 2 listening, 3 watching, 4 custom status
/// (always kept), 5 competing; Playing is on unless switched off, the rest are off unless switched on.
fn ignored(activity: &str, option: impl Fn(&str) -> Option<String>) -> bool {
    let (key, default) = match json::raw_field(activity, "type").as_deref() {
        Some("0") => ("playing", true),
        Some("1") => ("streaming", false),
        Some("2") => ("listening", false),
        Some("3") => ("watching", false),
        Some("5") => ("competing", false),
        _ => return false,
    };
    let name = json::str_field(activity, "name").unwrap_or_default().trim().to_lowercase();
    option(key).map_or(default, |v| v == "1")
        || option("names").is_some_and(|names| names.split(',').any(|n| !n.trim().is_empty() && n.trim().to_lowercase() == name))
}

/// The frame with its presence's activities rebuilt, or None to leave it unchanged.
pub fn rewrite_presence(frame: &str) -> Option<String> {
    let ignore = crate::enabled("IgnoreActivities");
    let no_games = crate::gameactivity::hides_games(); // GameActivityToggle: the panel button hides detected games
    let inject = crate::rpc::gateway_activity();
    if !ignore && !no_games && inject.is_none() {
        return None;
    }
    let (p0, p1) = presence(frame)?;
    let (a0, a1) = json::field_span(&frame[p0..p1], "activities")?;
    let mut kept: Vec<String> = json::array_objects(&frame[p0..p1], "activities")
        .into_iter()
        .filter(|a| !(no_games && json::raw_field(a, "type").as_deref() == Some("0")))
        .filter(|a| !(ignore && ignored(a, |key| crate::option(&format!("IgnoreActivities.{key}")))))
        .map(str::to_string)
        .collect();
    kept.extend(inject);
    Some(format!("{}[{}]{}", &frame[..p0 + a0], kept.join(","), &frame[p0 + a1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_what_is_asked() {
        // the fields Discord really sends; the inner "type" and "name" must not count
        let a = |kind: u8, name: &str| format!(r#"{{"name":"{name}","type":{kind},"state":"s","details":"\"type\":4","application_id":"1","metadata":{{"type":4,"name":"x"}},"platform":"desktop"}}"#);
        let keys = ["playing", "streaming", "listening", "watching", "competing"];
        for (n, kind) in [0u8, 1, 2, 3, 5].into_iter().enumerate() {
            assert_eq!(ignored(&a(kind, "Game"), |_| None), kind == 0); // out of the box
            for on in keys {
                assert_eq!(ignored(&a(kind, "Game"), |k| Some(if k == "names" { "" } else if k == on { "1" } else { "0" }.into())), on == keys[n]);
            }
            let by_name = |k: &str| Some(if k == "names" { "Other, GAME ,," } else { "0" }.to_string());
            assert!(ignored(&a(kind, "Game"), by_name) && !ignored(&a(kind, "Game 2"), by_name) && !ignored(&a(kind, ""), by_name));
        }
        assert!(!ignored(&a(4, "Game"), |k| Some(if k == "names" { "game" } else { "1" }.into())));
    }

    #[test]
    fn finds_the_presence() {
        let p = r#"{"status":"online","since":0,"activities":[],"afk":false}"#;
        for f in [format!(r#"{{"op":3,"d":{p}}}"#), format!(r#"{{"op":2,"d":{{"token":"t","properties":{{"presence":1}},"presence":{p},"compress":false}}}}"#)] {
            let (a, b) = presence(&f).unwrap();
            assert_eq!(&f[a..b], p);
        }
        assert!(presence(r#"{"op":2,"d":{"token":"t"}}"#).is_none());
    }

    #[test]
    fn rebuilds_activities() {
        let f = r#"{"op":3,"d":{"status":"online","since":0,"activities":[{"type":4,"name":"Custom Status","state":"hi"},{"type":0,"name":"Game"}],"afk":false}}"#;
        let (d0, d1) = crate::json::field_span(f, "d").unwrap();
        let (a0, a1) = crate::json::field_span(&f[d0..d1], "activities").unwrap();
        let out = format!("{}[{}]{}", &f[..d0 + a0], r#"{"type":4,"name":"Custom Status","state":"hi"}"#, &f[d0 + a1..]);
        assert_eq!(out, r#"{"op":3,"d":{"status":"online","since":0,"activities":[{"type":4,"name":"Custom Status","state":"hi"}],"afk":false}}"#);
    }
}
