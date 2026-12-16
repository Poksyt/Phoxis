//! CustomRPC: shows a custom activity ("Playing ...") on your profile, set through Discord's own local RPC pipe
//! (`\\.\pipe\discord-ipc-N`, the one games use), as a client of this same Discord process.
//!
//! Options (settings.txt): CustomRPC.appId (required: an application id from the Discord developer portal, its name is
//! what shows as "Playing ..."), CustomRPC.details, CustomRPC.state, CustomRPC.type (0 playing, 2 listening,
//! 3 watching, 5 competing), CustomRPC.largeImage (asset key or https URL), CustomRPC.largeText, CustomRPC.elapsed (1 =
//! show time since Discord started).
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[link(name = "kernel32")]
extern "system" {
    fn GetNamedPipeServerProcessId(pipe: *mut std::ffi::c_void, pid: *mut u32) -> i32;
}

static ON: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

pub fn apply(on: bool) {
    ON.store(on, Ordering::SeqCst);
    if on && !STARTED.swap(true, Ordering::SeqCst) {
        std::thread::spawn(run);
    }
}

fn esc(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\\' => "\\\\".chars().collect(),
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

fn frame(op: u32, json: &str) -> Vec<u8> {
    let mut b = op.to_le_bytes().to_vec();
    b.extend((json.len() as u32).to_le_bytes());
    b.extend(json.as_bytes());
    b
}

fn read_frame(p: &mut File) -> std::io::Result<(u32, String)> {
    let mut h = [0u8; 8];
    p.read_exact(&mut h)?;
    let mut body = vec![0u8; u32::from_le_bytes(h[4..8].try_into().unwrap()) as usize];
    p.read_exact(&mut body)?;
    Ok((u32::from_le_bytes(h[..4].try_into().unwrap()), String::from_utf8_lossy(&body).into_owned()))
}

/// The discord-ipc pipe served by this Discord process (another Discord may own other slots).
fn open_own_pipe() -> Option<File> {
    (0..10).find_map(|i| {
        let p = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok()?;
        let mut pid = 0;
        let ok = unsafe { GetNamedPipeServerProcessId(p.as_raw_handle() as _, &mut pid) } != 0;
        (ok && pid == std::process::id()).then_some(p)
    })
}

fn app_id() -> Option<String> {
    crate::option("CustomRPC.appId").filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Without an app id, CustomRPC rides on your presence updates instead: this activity (with CustomRPC.name) is added
/// to every presence frame Discord sends. It shows from Discord's next presence update (e.g. a status change).
pub fn gateway_activity() -> Option<String> {
    if !ON.load(Ordering::SeqCst) || app_id().is_some() {
        return None;
    }
    let name = crate::option("CustomRPC.name").filter(|n| !n.is_empty())?;
    let fields = fields();
    Some(format!("{{\"name\":\"{}\",{}}}", esc(&name), fields.join(",")))
}

fn fields() -> Vec<String> {
    let o = |k: &str| crate::option(&format!("CustomRPC.{k}"));
    let mut a = vec![format!("\"type\":{}", o("type").and_then(|t| t.parse::<u8>().ok()).unwrap_or(0))];
    for (key, field) in [("details", "details"), ("state", "state")] {
        if let Some(v) = o(key).filter(|v| !v.is_empty()) {
            a.push(format!("\"{field}\":\"{}\"", esc(&v)));
        }
    }
    if let Some(img) = o("largeImage").filter(|v| !v.is_empty()) {
        let text = o("largeText").map(|t| format!(",\"large_text\":\"{}\"", esc(&t))).unwrap_or_default();
        a.push(format!("\"assets\":{{\"large_image\":\"{}\"{text}}}", esc(&img)));
    }
    if o("elapsed").as_deref() == Some("1") {
        a.push(format!("\"timestamps\":{{\"start\":{}}}", crate::started_at()));
    }
    a
}

fn activity() -> Option<(String, String)> {
    Some((app_id()?, format!("{{{}}}", fields().join(","))))
}

fn run() {
    let mut nonce = 0u64;
    loop {
        if !ON.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let Some((app, act)) = activity() else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };
        let Some(mut pipe) = open_own_pipe() else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };
        let hello = frame(0, &format!("{{\"v\":1,\"client_id\":\"{app}\"}}"));
        if pipe.write_all(&hello).is_err() || read_frame(&mut pipe).map(|(_, j)| !j.contains("\"READY\"")).unwrap_or(true) {
            crate::log(&format!("CustomRPC: Discord refused application id {app}"));
            std::thread::sleep(Duration::from_secs(30));
            continue;
        }
        let mut sent = String::new();
        // keep the pipe open: the activity disappears when it closes
        while ON.load(Ordering::SeqCst) {
            match activity() {
                Some((a, act)) if a == app => {
                    if act != sent {
                        nonce += 1;
                        let cmd = format!(
                            "{{\"cmd\":\"SET_ACTIVITY\",\"args\":{{\"pid\":{},\"activity\":{act}}},\"nonce\":\"{nonce}\"}}",
                            std::process::id()
                        );
                        if pipe.write_all(&frame(1, &cmd)).is_err() {
                            break;
                        }
                        match read_frame(&mut pipe) {
                            Ok((_, reply)) if reply.contains("\"ERROR\"") => crate::log(&format!("CustomRPC: {reply}")),
                            Ok(_) => {}
                            Err(_) => break,
                        }
                        sent = act;
                    }
                }
                _ => break, // app id changed or removed: reconnect
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let _ = act;
    }
}
