//! Outgoing gateway frames. Phoenix turns every gateway command into its JSON frame with one function,
//! `encode(out: &mut Vec<u8>, cmd)`. We hook its entry and edit presence frames (op 3) after it runs:
//! IgnoreActivities removes activities, CustomRPC (without an app id) adds one.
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

/// Redirects `func` to `hook` and returns a trampoline that runs the original. The first 18 bytes must be the
/// position-independent prologue `push rbp; push rsi; push rdi; sub rsp, imm32; lea rbp, [rsp+imm32]`.
pub(crate) unsafe fn inline_hook(func: usize, hook: usize) -> Option<usize> {
    let p = std::slice::from_raw_parts(func as *const u8, 18);
    if p[..6] != [0x55, 0x56, 0x57, 0x48, 0x81, 0xec] || p[10..14] != [0x48, 0x8d, 0xac, 0x24] {
        return None;
    }
    hook_prologue(func, hook, 18)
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
    unsafe {
        match inline_hook(encode, hook as Encode as usize) {
            Some(t) => ORIGINAL = t,
            None => crate::log("frames: encoder prologue changed; IgnoreActivities and CustomRPC names are off"),
        }
    }
}

extern "C" fn hook(out: *mut RVec, cmd: *mut c_void) -> *mut RVec {
    let original: Encode = unsafe { std::mem::transmute(ORIGINAL) };
    let r = original(out, cmd);
    unsafe {
        let v = &mut *out;
        let frame = std::str::from_utf8(std::slice::from_raw_parts(v.ptr, v.len)).unwrap_or("");
        crate::fakenitro::on_frame(frame);
        if frame.starts_with("{\"op\":3,") {
            if let Some(new) = rewrite_presence(frame) {
                crate::log(&format!("frames: sent presence {}", new.chars().take(300).collect::<String>()));
                set(v, new.as_bytes());
            }
        }
    }
    r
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

/// The frame with its `d.activities` array rebuilt, or None to leave it unchanged.
pub fn rewrite_presence(frame: &str) -> Option<String> {
    let ignore = crate::enabled("IgnoreActivities");
    let no_games = crate::gameactivity::hides_games(); // GameActivityToggle: the panel button hides detected games
    let inject = crate::rpc::gateway_activity();
    let (d0, d1) = json::field_span(frame, "d")?;
    let d = &frame[d0..d1];
    // CustomIdle: while Phoenix reports you away, show idle (Discord's classic auto-idle)
    let idle = crate::enabled("CustomIdle")
        && json::raw_field(d, "afk").as_deref() == Some("true")
        && json::str_field(d, "status").as_deref() == Some("online");
    let frame = if idle { frame.replacen("\"status\":\"online\"", "\"status\":\"idle\"", 1) } else { frame.to_string() };
    if !ignore && !no_games && inject.is_none() {
        return idle.then_some(frame);
    }
    let frame = frame.as_str();
    let (d0, d1) = json::field_span(frame, "d")?;
    let d = &frame[d0..d1];
    let (a0, a1) = json::field_span(d, "activities")?;
    let names: Vec<String> = crate::option("IgnoreActivities.names")
        .unwrap_or_default()
        .split(',')
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    // activity types: 0 playing, 1 streaming, 2 listening, 3 watching, 4 custom status, 5 competing; Playing is on
    // unless switched off in the popup, the rest are off unless switched on
    let hide_type = |t: &str| {
        let (key, default) = match t {
            "0" => ("playing", true),
            "1" => ("streaming", false),
            "2" => ("listening", false),
            "3" => ("watching", false),
            "5" => ("competing", false),
            _ => return false,
        };
        crate::option(&format!("IgnoreActivities.{key}")).map_or(default, |v| v == "1")
    };
    let mut kept: Vec<String> = json::array_objects(d, "activities")
        .into_iter()
        .filter(|a| {
            let kind = json::raw_field(a, "type").unwrap_or_default();
            if no_games && kind == "0" {
                return false;
            }
            if !ignore || kind == "4" {
                return true;
            }
            let name = json::str_field(a, "name").unwrap_or_default().to_lowercase();
            !(hide_type(&kind) || names.contains(&name))
        })
        .map(str::to_string)
        .collect();
    kept.extend(inject);
    Some(format!("{}[{}]{}", &frame[..d0 + a0], kept.join(","), &frame[d0 + a1..]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rebuilds_activities() {
        let f = r#"{"op":3,"d":{"status":"online","since":0,"activities":[{"type":4,"name":"Custom Status","state":"hi"},{"type":0,"name":"Game"}],"afk":false}}"#;
        let (d0, d1) = crate::json::field_span(f, "d").unwrap();
        let (a0, a1) = crate::json::field_span(&f[d0..d1], "activities").unwrap();
        let out = format!("{}[{}]{}", &f[..d0 + a0], r#"{"type":4,"name":"Custom Status","state":"hi"}"#, &f[d0 + a1..]);
        assert_eq!(out, r#"{"op":3,"d":{"status":"online","since":0,"activities":[{"type":4,"name":"Custom Status","state":"hi"}],"afk":false}}"#);
    }
}
