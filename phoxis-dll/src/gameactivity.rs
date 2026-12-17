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

/// Whether Discord's theme is light, read off the screen just below the mic button (Discord has many themes and
/// gradients; this is the colour actually behind the panel). Rechecked every 2 seconds.
fn light_theme() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetDC(h: *mut c_void) -> *mut c_void;
        fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetPixel(dc: *mut c_void, x: i32, y: i32) -> u32;
    }
    static LAST: std::sync::Mutex<Option<(bool, std::time::Instant)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((light, at)) = *last {
        if at.elapsed().as_secs() < 2 {
            return light;
        }
    }
    let Some((r, _)) = *MUTE.lock().unwrap_or_else(|e| e.into_inner()) else { return false };
    let c = unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let c = GetPixel(dc, r[0] + r[2] / 2, r[1] + r[3] + 4);
        ReleaseDC(std::ptr::null_mut(), dc);
        c
    };
    let light = c != 0xffff_ffff && (c & 0xff) * 299 + (c >> 8 & 0xff) * 587 + (c >> 16 & 0xff) * 114 > 128_000;
    *last = Some((light, std::time::Instant::now()));
    light
}

pub fn set_mute_rect(r: [i32; 4]) {
    *MUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some((r, std::time::Instant::now()));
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
            PostMessageW(hwnd, 0x0200, 0, (((p[1] + dy) as isize & 0xffff) << 16) | (p[0] as isize & 0xffff));
        }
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
// Its switch's closure holds {h0, h1, kind}: a weak handle to Discord's client and the setting (22), and calls
// set(kind, value, h0, h1, app). That handle exists only in the Activity Privacy page, so the installer's stubs hand
// phoxis every such closure when that page builds its switches (`capture`) and every flip of them (`seen`). The app
// (GPUI's &mut App) is the first field of the user panel's render Context, passed with the panel button.

/// Posted to Discord's window to toggle on its UI thread (Discord's code must not run elsewhere).
pub const WM_TOGGLE: u32 = 0x8050;
const SHARE_ACTIVITY: u8 = 22; // Discord's number for "Share my activity" (seen flipping it on 101652)
static HANDLE: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

extern "C" fn capture(_rcx: usize, _rdx: usize, closure: *const usize, _r9: usize) {
    unsafe {
        if !closure.is_null() && *(closure as *const u8).add(0x10) == SHARE_ACTIVITY {
            if HANDLE.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                crate::log("GameActivityToggle: found Discord's Share my activity switch");
            }
            *HANDLE.lock().unwrap_or_else(|e| e.into_inner()) = Some((*closure, *closure.add(1)));
        }
    }
}

extern "C" fn seen(kind: usize, value: usize, h0: usize, h1: usize) {
    if kind as u8 == SHARE_ACTIVITY {
        *HANDLE.lock().unwrap_or_else(|e| e.into_inner()) = Some((h0, h1));
        crate::set_option(KEY, if value & 1 != 0 { "0" } else { "1" });
        redraw(crate::dblclick::main_window());
    }
}

/// Fills the installer's slots with `capture` and `seen`.
pub fn install() {
    unsafe {
        crate::write_mem(at(F::PrivacyCapture), &(capture as extern "C" fn(usize, usize, *const usize, usize) as usize).to_le_bytes());
        crate::write_mem(at(F::PrivacySeen), &(seen as extern "C" fn(usize, usize, usize, usize) as usize).to_le_bytes());
    }
}

/// Switches game activity: Discord's own setting when its handle is known (Activity Privacy was opened this session),
/// else only the presence filter in frames.rs. Runs on Discord's UI thread.
pub extern "C" fn toggle(_window: *mut c_void, _app: *mut c_void) {
    let now = !hidden();
    let handle = HANDLE.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if handle {
        // Discord's setter needs its app while nothing else holds it: the panel's next render (panel_button) runs it
        PENDING.store(if now { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    }
    crate::set_option(KEY, if now { "1" } else { "0" });
    crate::log(&format!("GameActivityToggle: game activity hidden = {now} (Discord's setting too: {handle})"));
    redraw(crate::dblclick::main_window()); // so the icon changes, and the panel renders
}


fn checked_read(a: usize) -> Option<usize> {
    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(p: isize, a: usize, b: *mut usize, n: usize, r: *mut usize) -> i32;
        fn GetCurrentProcess() -> isize;
    }
    let mut v = 0usize;
    let mut got = 0usize;
    (a > 0x10000 && unsafe { ReadProcessMemory(GetCurrentProcess(), a, &mut v, 8, &mut got) } != 0 && got == 8).then_some(v)
}

/// A change for Discord's setting waiting for the panel's render: 1 stop sharing, 2 share.
static PENDING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Discord's App (&mut App), from the user panel's render: its stack frame keeps the App in several places, reached
/// through the registers saved in crate::CALLER_REGS (rbx, rbp, rsi, r15). Found on 101652 by searching for the App
/// the Share switch passes; used only when at least three of them agree.
fn app_from_render() -> Option<usize> {
    let r = unsafe { *std::ptr::addr_of!(crate::CALLER_REGS) };
    let vals: Vec<usize> = [(r[0], 0x1d8), (r[1], 0x2e8), (r[3], 0x80), (r[7], 0x2e8)]
        .iter().filter_map(|&(b, o)| checked_read(b.wrapping_add(o))).collect();
    let best = vals.iter().copied().max_by_key(|v| vals.iter().filter(|w| *w == v).count())?;
    (vals.iter().filter(|w| **w == best).count() >= 3 && checked_read(best).is_some()).then_some(best)
}

fn apply_pending() {
    let app = app_from_render().unwrap_or(0);
    let p = PENDING.swap(0, std::sync::atomic::Ordering::Relaxed);
    let handle = *HANDLE.lock().unwrap_or_else(|e| e.into_inner());
    if p != 0 && app == 0 {
        crate::log("GameActivityToggle: couldn't find Discord's app, only hiding the game from presence");
    }
    if let (1 | 2, Some((h0, h1)), true) = (p, handle, app != 0) {
        let set: extern "C" fn(u32, u32, usize, usize, usize) = unsafe { std::mem::transmute(at(F::PrivacySet)) };
        set(SHARE_ACTIVITY as u32, (p == 2) as u32, h0, h1, app);
        crate::log("GameActivityToggle: changed Discord's Share my activity");
    }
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
    {
        apply_pending();
    }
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
