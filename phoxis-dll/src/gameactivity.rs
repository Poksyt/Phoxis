//! GameActivityToggle: a button left of the mic button in Discord's user panel (bottom left).
//! It switches `GameActivityToggle.hidden`; while that is on, frames.rs removes detected games (activity type 0)
//! from the presence frames Phoenix sends, so nobody sees what you play. Custom status stays.
//!
//! The installer redirects the `row.child(mic_group)` call in the user panel's render function to a stub that runs
//! `phoxis_page(row, PAGE_PANEL)`; `panel_button` adds a mana node (Discord's own UI tree) with the icon to that row.
//! A click on a mana node is turned into a message for the user panel's update function, and the panel accepts only its
//! own message type; so the node has no click handler. dblclick.rs sees the click instead: it is in the 32px left of
//! the mic button (found through UI Automation by its id, `user-panel-mute`).
use std::ffi::c_void;

use crate::{at, F};

/// Pseudo page number the installer's user panel stub passes to `phoxis_page`.
pub const PAGE_PANEL: u8 = 200;
const ICON_GAME_CONTROLLER: &str = "GameController";
const KEY: &str = "GameActivityToggle.hidden";

pub fn hidden() -> bool {
    crate::option(KEY).map_or(false, |v| v == "1")
}

/// True when the button has switched game activity off (frames.rs asks this for every presence frame).
pub fn hides_games() -> bool {
    crate::enabled("GameActivityToggle") && hidden()
}

// ---- hover and press, tracked from the window's mouse messages (the node is drawn by Discord, without states) ----

/// The mic button's screen rectangle (x, y, w, h) from UI Automation and when it was read; the button is the same
/// size, just left of it.
static MUTE: std::sync::Mutex<Option<([i32; 4], std::time::Instant)>> = std::sync::Mutex::new(None);
static ASKED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// 0 idle, 1 hovered, 2 pressed
static STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the button's place is known, so clicks are handled here (else the helper checks them).
pub fn knows_place() -> bool {
    let mut p = [0i32; 2];
    unsafe { GetCursorPos(&mut p) };
    hit(p).is_some()
}

/// The mic button's place on screen, once known.
pub fn mute_rect() -> Option<[i32; 4]> {
    MUTE.lock().unwrap_or_else(|e| e.into_inner()).map(|m| m.0)
}

fn light_theme() -> bool {
    crate::theme::light()
}

pub fn set_mute_rect(r: [i32; 4]) {
    let before = MUTE.lock().unwrap_or_else(|e| e.into_inner()).replace((r, std::time::Instant::now()));
    if before.is_none() {
        crate::theme::settings_changed(); // what was drawn until now had no colour to go by
    }
}

/// Whether the screen point is on the button: None while the mic's place isn't known (recently).
fn hit(p: [i32; 2]) -> Option<bool> {
    let m = *MUTE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, at) = m?;
    if at.elapsed() > std::time::Duration::from_secs(5) {
        return None;
    }
    Some(p[0] >= r[0] - r[2] && p[0] < r[0] && p[1] >= r[1] && p[1] < r[1] + r[3])
}

/// Mouse messages of Discord's main window (from dblclick.rs). Returns true when the click was the button's.
pub fn on_mouse(hwnd: *mut c_void, msg: u32) -> bool {
    if !crate::enabled("GameActivityToggle") {
        return false;
    }
    let mut p = [0i32; 2];
    let mut win = [0i32; 4];
    unsafe {
        GetCursorPos(&mut p);
        GetWindowRect(hwnd, &mut win);
    }
    // the user panel is in the window's bottom left corner
    let near = p[1] > win[3] - 160 && p[0] < win[0] + 700;
    if near && hit(p).is_none() {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        if asked.map_or(true, |t| t.elapsed() > std::time::Duration::from_millis(800)) {
            *asked = Some(std::time::Instant::now());
            crate::dblclick::ask(&format!("rect {}", hwnd as isize));
        }
    }
    let on = near && hit(p) == Some(true);
    let old = STATE.load(std::sync::atomic::Ordering::Relaxed);
    let new = match msg {
        0x0201 if on => 2,                // WM_LBUTTONDOWN
        0x0202 => on as u8,               // WM_LBUTTONUP
        _ if !on => 0,
        _ => if old == 2 { 2 } else { 1 },
    };
    if new != old {
        STATE.store(new, std::sync::atomic::Ordering::Relaxed);
        redraw(hwnd);
    }
    msg == 0x0202 && on && old == 2
}

/// After Discord handled a mouse message: over the button, show the hand like its other buttons.
pub fn cursor() {
    if STATE.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), 32649 as *const u16)) }; // IDC_HAND
    }
}

/// Makes Discord render again: a mouse move just above the real cursor and back (the hover change re-renders).
fn redraw(hwnd: *mut c_void) {
    let mut p = [0i32; 2];
    unsafe {
        GetCursorPos(&mut p);
        ScreenToClient(hwnd, &mut p);
        for dy in [-60, 0] {
            PostMessageW(hwnd, 0x0200, crate::filterbar::POKE, (((p[1] + dy) as isize & 0xffff) << 16) | (p[0] as isize & 0xffff));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_show_current_game() {
        // status (11) { show_current_game (3) { value (1): false } } and with true
        assert_eq!(show_current_game(&[0x5a, 0x04, 0x1a, 0x02, 0x08, 0x00]), Some(false));
        assert_eq!(show_current_game(&[0x5a, 0x04, 0x1a, 0x02, 0x08, 0x01]), Some(true));
        assert_eq!(show_current_game(&[0x5a, 0x00]), None);
        assert_eq!(base64_decode("WgQaAggA").as_deref(), Some(&[0x5a, 0x04, 0x1a, 0x02, 0x08, 0x00][..]));
    }
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn GetWindowRect(h: *mut c_void, r: *mut [i32; 4]) -> i32;
    fn ScreenToClient(h: *mut c_void, p: *mut [i32; 2]) -> i32;
    fn PostMessageW(h: *mut c_void, m: u32, w: usize, l: isize) -> i32;
    fn SetCursor(c: *mut c_void) -> *mut c_void;
    fn LoadCursorW(i: *mut c_void, n: *const u16) -> *mut c_void;
}

// ---- Discord's own "Share my activity" setting (Settings > Activity Privacy) ----
//
// Discord's setter is set(kind, value, h0, h1, app), where (h0, h1) names the logged-in session and app is GPUI's
// &mut App. The user panel's view has both, so a click waits for its next render (`apply_pending`). The installer's
// stub hands phoxis every flip of a switch on Discord's Activity Privacy page (`seen`).

/// Posted to Discord's window to toggle on its UI thread (Discord's code must not run elsewhere).
pub const WM_TOGGLE: u32 = 0x8050;
const SHARE_ACTIVITY: u8 = 22; // Discord's number for "Share my activity"

extern "C" fn seen(_client: usize, kind: usize, value: usize, _: usize) {
    if kind as u8 == SHARE_ACTIVITY {
        crate::set_option(KEY, if value & 1 != 0 { "0" } else { "1" });
        redraw(crate::dblclick::main_window());
    }
}

// ---- the same setting as Discord keeps it: settings are a protobuf where status (field 11) > show_current_game (3)
// is a BoolValue (value: 1). Phoenix caches them in its cache.sqlite (user_settings_proto, "settings.preloaded"),
// read through Windows' own SQLite at start; USER_SETTINGS_PROTO_UPDATE brings changes (base64) ----

/// Discord's "Share my activity", once known: 0 unknown, 1 on, 2 off.
static SHARES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    };
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|&c| c != b'=') {
        acc = acc << 6 | val(c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The fields of one protobuf message: (field number, varint value or length-delimited bytes).
fn fields(mut b: &[u8]) -> Vec<(u64, u64, &[u8])> {
    fn varint(b: &mut &[u8]) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let (&x, rest) = b.split_first()?;
            *b = rest;
            v |= ((x & 0x7f) as u64) << (7 * i);
            if x < 0x80 {
                return Some(v);
            }
        }
        None
    }
    let mut out = vec![];
    while let Some(key) = varint(&mut b) {
        let (field, wire) = (key >> 3, key & 7);
        match wire {
            0 => match varint(&mut b) { Some(v) => out.push((field, v, &[][..])), None => break },
            2 => {
                let Some(n) = varint(&mut b) else { break };
                if n as usize > b.len() { break }
                let (data, rest) = b.split_at(n as usize);
                out.push((field, 0, data));
                b = rest;
            }
            1 if b.len() >= 8 => b = &b[8..],
            5 if b.len() >= 4 => b = &b[4..],
            _ => break,
        }
    }
    out
}

/// status.show_current_game in the settings protobuf, if it is there.
fn show_current_game(proto: &[u8]) -> Option<bool> {
    let status = fields(proto).into_iter().rev().find(|f| f.0 == 11)?.2;
    let wrapper = fields(status).into_iter().rev().find(|f| f.0 == 3)?.2;
    Some(fields(wrapper).iter().any(|f| f.0 == 1 && f.1 != 0))
}

/// Discord's settings arrived: in full (`full`: an unset value means sharing, Discord's default) or as a change.
/// The button follows Discord's setting.
fn on_settings(proto: &[u8], full: bool) {
    let Some(shares) = show_current_game(proto).or(full.then_some(true)) else { return };
    SHARES.store(if shares { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    sync();
}

/// The settings Phoenix cached from the last session: its newest cache.sqlite, read-only, through winsqlite3.dll.
fn cached_settings() -> Option<Vec<u8>> {
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(n: *const u16) -> *mut c_void;
        fn GetProcAddress(m: *mut c_void, n: *const u8) -> *mut c_void;
    }
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?;
    // Discord moved its data from %LOCALAPPDATA%\<flavour>-PhoenixData into its install folder
    let old = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(format!("{}-PhoenixData", root.file_name()?.to_string_lossy()));
    let db = [root.join("phoenix"), old].iter().filter_map(|d| std::fs::read_dir(d.join("store")).ok()).flatten().flatten()
        .map(|d| d.path().join("cache.sqlite"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p))).max()?.1;
    unsafe {
        let name: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let lib = LoadLibraryW(name.as_ptr());
        if lib.is_null() {
            return None;
        }
        let f = |n: &str| GetProcAddress(lib, n.as_ptr());
        let (open, prepare, step, blob, bytes, finalize, close) = (f("sqlite3_open_v2\0"), f("sqlite3_prepare_v2\0"),
            f("sqlite3_step\0"), f("sqlite3_column_blob\0"), f("sqlite3_column_bytes\0"), f("sqlite3_finalize\0"), f("sqlite3_close\0"));
        if [open, prepare, step, blob, bytes, finalize, close].iter().any(|p| p.is_null()) {
            return None;
        }
        let open: extern "system" fn(*const u8, *mut *mut c_void, i32, *const u8) -> i32 = std::mem::transmute(open);
        let prepare: extern "system" fn(*mut c_void, *const u8, i32, *mut *mut c_void, *mut c_void) -> i32 = std::mem::transmute(prepare);
        let step: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(step);
        let blob: extern "system" fn(*mut c_void, i32) -> *const u8 = std::mem::transmute(blob);
        let bytes: extern "system" fn(*mut c_void, i32) -> i32 = std::mem::transmute(bytes);
        let finalize: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(finalize);
        let close: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(close);
        let path = format!("{}\0", db.to_string_lossy());
        let mut h = std::ptr::null_mut();
        if open(path.as_ptr(), &mut h, 1, std::ptr::null()) != 0 { // SQLITE_OPEN_READONLY
            close(h);
            return None;
        }
        let mut stmt = std::ptr::null_mut();
        let sql = "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded'\0";
        let mut out = None;
        if prepare(h, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0 {
            if step(stmt) == 100 { // SQLITE_ROW
                let (p, n) = (blob(stmt, 0), bytes(stmt, 0));
                if !p.is_null() && n > 0 {
                    out = Some(std::slice::from_raw_parts(p, n as usize).to_vec());
                }
            }
            finalize(stmt);
        }
        close(h);
        out
    }
}

/// The settings event Discord sends when a setting changes: {"settings": {"type": 1, "proto": ".."}, "partial": ..}
pub fn on_settings_event(j: &str) {
    let s = crate::json::object(j, "settings").unwrap_or(j);
    if crate::json::raw_field(s, "type").as_deref() == Some("1") {
        if let Some(p) = crate::json::str_field(s, "proto").and_then(|p| base64_decode(&p)) {
            on_settings(&p, crate::json::raw_field(j, "partial").as_deref() == Some("false"));
        }
    }
}

/// Makes the button match Discord's setting, when that is known.
fn sync() {
    let hide = match SHARES.load(std::sync::atomic::Ordering::Relaxed) {
        1 => "0",
        2 => "1",
        _ => return,
    };
    if crate::option(KEY).as_deref() != Some(hide) {
        crate::set_option(KEY, hide);
        crate::log("GameActivityToggle: matched Discord's Share my activity");
        redraw(crate::dblclick::main_window());
    }
}

/// Switched on (also at start): the button starts out as Discord's setting is. Off Discord's loader lock and UI thread.
pub fn apply(on: bool) {
    if on {
        std::thread::spawn(|| {
            // Discord may still have its database locked while it starts
            for _ in 0..5 {
                if SHARES.load(std::sync::atomic::Ordering::Relaxed) != 0 {
                    break;
                }
                if let Some(p) = cached_settings() {
                    on_settings(&p, true);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            if SHARES.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                crate::log("GameActivityToggle: couldn't read Discord's cached settings");
            }
            sync();
        });
    }
}

/// Fills the installer's slot with `seen`.
pub fn install() {
    unsafe {
        crate::write_mem(at(F::PrivacySeen), &(seen as extern "C" fn(usize, usize, usize, usize) as usize).to_le_bytes());
    }
}

/// Switches game activity: Discord's own setting when the installer found how, and the presence filter in frames.rs.
/// Runs on Discord's UI thread.
pub extern "C" fn toggle(_window: *mut c_void, _app: *mut c_void) {
    let now = !hidden();
    let discord = crate::off(F::SessionOf) != 0;
    if discord {
        // Discord's setter needs its app while nothing else holds it: the panel's next render runs it
        PENDING.store(if now { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    }
    crate::set_option(KEY, if now { "1" } else { "0" });
    crate::log(&format!("GameActivityToggle: game activity hidden = {now} (Discord's setting too: {discord})"));
    redraw(crate::dblclick::main_window()); // so the icon changes, and the panel renders
}

/// A change for Discord's setting waiting for the panel's render: 1 stop sharing, 2 share.
static PENDING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Runs a waiting change. Called first thing for page 201: its caller, the user panel's view, keeps its window and app
/// in registers.
pub(crate) fn apply_pending() {
    let p = PENDING.swap(0, std::sync::atomic::Ordering::Relaxed);
    if p == 0 {
        return;
    }
    unsafe {
        let regs = *std::ptr::addr_of!(crate::CALLER_REGS);
        let (window, app) = (regs[crate::off(F::HostWindow)], regs[crate::off(F::HostApp)]);
        let session_of: extern "C" fn(usize, usize) -> usize = std::mem::transmute(at(F::SessionOf));
        let set: extern "C" fn(u32, u32, usize, usize, usize) = std::mem::transmute(at(F::PrivacySet));
        let (h0, h1): (usize, usize);
        // it returns a pair in rax and rdx, which `extern "C"` can't express here
        std::arch::asm!("sub rsp, 32", "call {ids}", "add rsp, 32", ids = in(reg) at(F::SessionIds),
            inout("rcx") session_of(window, app) => _, out("rax") h0, out("rdx") h1, clobber_abi("C"));
        set(SHARE_ACTIVITY as u32, (p == 2) as u32, h0, h1, app);
    }
    crate::log("GameActivityToggle: changed Discord's Share my activity");
}

/// Discord's icon leaf for mana nodes, as the mic/deafen chevrons use it.
#[repr(C)]
struct IconLeaf {
    kind: u32, // 6: a sized icon
    size: f32,
    zero: [u8; 16],
    id: u16,
    one: u16,
}

pub fn panel_button(row: *mut u8, cx: *mut c_void) -> *mut u8 {
    let _ = cx;
    if row.is_null() || !crate::enabled("GameActivityToggle") {
        return row;
    }
    let off = hidden();
    unsafe {
        let new: extern "C" fn() -> usize = std::mem::transmute(at(F::NodeNew));
        let id: extern "C" fn(usize, *const u8, usize) -> usize = std::mem::transmute(at(F::NodeId));
        let style: extern "C" fn(*mut usize) -> *mut u8 = std::mem::transmute(at(F::NodeStyle));
        let icon_child: extern "C" fn(usize, *const IconLeaf) -> usize = std::mem::transmute(at(F::IconChild));
        let child: extern "C" fn(*mut u8, usize) -> *mut u8 = std::mem::transmute(at(F::PanelChild));

        let name = "phoxis-game-activity";
        let mut node = id(new(), name.as_ptr(), name.len());
        let st = style(&mut node);
        for o in [0x1e8, 0x1f0] {
            *(st.add(o) as *mut u64) = crate::px(32.0);
        }
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(4.0);
        }
        *st.add(0x279) = 4; // align_items: Center
        *st.add(0x27c) = 4; // justify_content: Center
        *st.add(0x277) = 1; // display: Flex, so the centring below applies (as Discord's own icon boxes)
        let state = STATE.load(std::sync::atomic::Ordering::Relaxed);
        // like Discord's own icon buttons: a translucent box on hover, a bit stronger while pressed. While the game
        // is hidden the box is always there, a darker patch as behind a muted mic (measured off Discord's).
        // On light themes it is a lighter patch instead (also measured).
        let light = light_theme();
        let patch = if light { 1.0 } else { 0.0 };
        let color = match (off, state) {
            (true, 2) => Some([0.0, 0.0, patch, if light { 0.3 } else { 0.36 }]),
            (true, 1) => Some([0.0, 0.0, patch, if light { 0.2 } else { 0.28 }]),
            (true, _) => Some([0.0, 0.0, patch, if light { 0.12 } else { 0.2 }]),
            (false, 2) => Some([0.0, 0.0, 0.6, 0.24]),
            (false, 1) => Some([0.0, 0.0, 0.6, 0.14]),
            _ => None,
        };
        if let Some(c) = color {
            let bg = st.add(0x150); // Background { tag: Solid, color_space, solid: Hsla, .. } (0x48 bytes)
            std::ptr::write_bytes(bg, 0, 0x48);
            *(bg.add(8) as *mut [f32; 4]) = c;
        }
        if off {
            *(st.add(0x88) as *mut u32) = 1; // text color: Some(red)
            // the muted mic's red, a deeper one on light themes
            *(st.add(0x8c) as *mut [f32; 4]) = if light { [0.989, 0.65, 0.45, 1.0] } else { [0.993, 0.59, 0.51, 1.0] };
        }
        let leaf = IconLeaf { kind: 6, size: 20.0, zero: [0; 16], id: crate::icon(ICON_GAME_CONTROLLER), one: 1 };
        node = icon_child(node, &leaf);
        child(row, node)
    }
}
