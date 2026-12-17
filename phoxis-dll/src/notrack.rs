//! NoTrack (telemetry off) and AlwaysTrust (no link / file warnings). Everything is a small live patch of Discord's
//! code or data, located by the installer; each can be switched back at runtime, restoring the original bytes.
//! - science: Phoenix serialises every analytics event with one function (`{"type":NAME,"properties":{...}}`) into a
//!   batch Vec; we hook it and cut the event back out of the Vec (and fix the comma the caller wrote) unless it is a
//!   badge event. With nothing allowed the `/science` route is also broken so a batch can't be accepted.
//! - metrics: the `/metrics/v2` route is made to not exist (like SilentTyping's typing route).
//! - Sentry: both DSN hosts end in `sentry.io`; `s.invalid` (same length) can't resolve. Read at start-up, so this
//!   only holds from the next start (the patch itself is applied when phoxis loads, before Discord reads it).
use std::ffi::c_void;
use std::sync::Mutex;

use crate::{at, enabled, option, write_mem, F};

static SAVED: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());

/// Writes `new` at `addr` (on) or what was there the first time we touched it (off).
unsafe fn patch(addr: usize, new: &[u8], on: bool) {
    let mut s = SAVED.lock().unwrap();
    let i = match s.iter().position(|x| x.0 == addr) {
        Some(i) => i,
        None => {
            s.push((addr, std::slice::from_raw_parts(addr as *const u8, new.len()).to_vec()));
            s.len() - 1
        }
    };
    write_mem(addr, if on { new } else { &s[i].1 });
}

fn badge_tracking() -> bool {
    option("NoTrack.allowBadgeTracking").map_or(true, |v| v == "1")
}

// ---- analytics events ----

#[repr(C)]
struct RVec {
    cap: usize,
    ptr: *mut u8,
    len: usize,
}
type Serialize = extern "C" fn(*mut RVec, *const u8, usize, *mut c_void, usize);
static mut ORIGINAL: usize = 0;
/// (vec, len) after the first event of a batch was dropped, so the comma written before the next one can be removed
static FIRST_DROPPED: Mutex<(usize, usize)> = Mutex::new((0, 0));

/// Events Discord's badges are computed from: games played and streams hosted.
/// shortcut: stream events are kept when their text says context stream and not receiver, as Vencord does.
fn allowed(name: &str, text: &str) -> bool {
    match name {
        "launch_game" | "running_game_heartbeat" => true,
        "media_session_joined" | "video_stream_started" | "video_stream_ended" => {
            text.contains("\"context\":\"stream\"") && !text.contains("\"participant_type\":\"receiver\"")
        }
        _ => false,
    }
}

extern "C" fn hook(out: *mut RVec, name: *const u8, n: usize, props: *mut c_void, extra: usize) {
    unsafe {
        let original: Serialize = std::mem::transmute(ORIGINAL);
        let on = enabled("NoTrack");
        if !on {
            return original(out, name, n, props, extra);
        }
        let v = &mut *out;
        sync_route(on);
        // a comma left over from a dropped first event of this batch
        {
            let mut f = FIRST_DROPPED.lock().unwrap();
            if f.0 == out as usize && v.len == f.1 + 1 && *v.ptr.add(v.len - 1) == b',' {
                v.len -= 1;
            }
            *f = (0, 0);
        }
        let start = v.len;
        original(out, name, n, props, extra);
        let keep = badge_tracking() && {
            let name = std::str::from_utf8(std::slice::from_raw_parts(name, n)).unwrap_or("");
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(v.ptr.add(start), v.len - start));
            allowed(name, &text)
        };
        if !keep {
            v.len = start;
            if start > 0 && *v.ptr.add(start - 1) == b',' {
                v.len -= 1;
            } else {
                *FIRST_DROPPED.lock().unwrap() = (out as usize, start);
            }
        }
    }
}

/// `/science` is only left alone while badge events may be sent.
fn sync_route(on: bool) {
    static LAST: Mutex<Option<bool>> = Mutex::new(None);
    let block = on && !badge_tracking();
    let mut l = LAST.lock().unwrap();
    if *l != Some(block) {
        *l = Some(block);
        unsafe { patch(at(F::SciRoute) + 7, b"E", block) };
    }
}

fn install_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let f = at(F::SciEvent);
        let p = std::slice::from_raw_parts(f as *const u8, 19);
        // push r15,r14,r13,r12,rsi,rdi,rbp,rbx; sub rsp, imm8 (16 bytes) or imm32 (19 bytes)
        let len = match p {
            [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, _, ..] => 16,
            [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, ..] => 19,
            _ => 0,
        };
        match if len > 0 { crate::frames::hook_prologue(f, hook as *const () as usize, len) } else { None } {
            Some(t) => {
                ORIGINAL = t;
                crate::log("notrack: analytics events hooked");
            }
            None => crate::log("notrack: analytics serializer changed; events are not filtered"),
        }
    });
}

/// Host of a Sentry DSN (`...@oNNN.ingest.sentry.io/ID`) starts at `at`; its last nine bytes are `sentry.io`.
unsafe fn sentry(host: usize, on: bool) {
    let mut end = host;
    while *(end as *const u8) != b'/' && end - host < 64 {
        end += 1;
    }
    let tail = std::slice::from_raw_parts((end - 9) as *const u8, 9);
    if tail == b"sentry.io" || tail == b"s.invalid" {
        patch(end - 9, b"s.invalid", on);
    }
}

pub fn apply(on: bool) {
    unsafe {
        install_hook();
        sync_route(on);
        patch(at(F::MetricsRoute) + 10, b"x", on); // "/metrics/v2" -> "/metrics/vx"
        sentry(at(F::Dsn1), on);
        sentry(at(F::Dsn2), on);
    }
}

// ---- AlwaysTrust ----

pub fn always_trust(on: bool) {
    unsafe {
        // the open-link function's last trust check, `je open` (0f 84 rel32), falls through to the confirm modal when the
        // link isn't trusted: make it `jmp open; nop`, so every link opens directly
        let site = at(F::TrustLink);
        let orig = SAVED.lock().unwrap().iter().find(|x| x.0 == site).map(|x| x.1.clone())
            .unwrap_or_else(|| std::slice::from_raw_parts(site as *const u8, 6).to_vec());
        if orig[..2] == [0x0f, 0x84] {
            let target = site as i64 + 6 + i32::from_le_bytes([orig[2], orig[3], orig[4], orig[5]]) as i64;
            let rel = ((target - (site as i64 + 5)) as i32).to_le_bytes();
            patch(site, &[0xe9, rel[0], rel[1], rel[2], rel[3], 0x90], on);
        }
        // fn(extension) -> bool "can run code": always false
        patch(at(F::DangerExt), &[0x31, 0xc0, 0xc3], on);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn badge_events() {
        assert!(super::allowed("launch_game", ""));
        assert!(!super::allowed("app_opened", ""));
        assert!(super::allowed("video_stream_started", r#"{"context":"stream","participant_type":"streamer"}"#));
        assert!(!super::allowed("video_stream_started", r#"{"context":"stream","participant_type":"receiver"}"#));
        assert!(!super::allowed("media_session_joined", r#"{"context":"call"}"#));
    }
}
