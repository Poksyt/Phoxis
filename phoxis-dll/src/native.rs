//! Phoxis UI drawn with Discord's own elements, instead of separate windows: a plugin's settings shown in place on
//! the Plugins page (switches, choice buttons, steppers, text fields, actions) and the "Restart Discord" banner.
//!
//! Clicks reach `click` with a number saying what was clicked (see `Click`), so one handler serves every button.
//! Text fields work like the plugin search: typing is caught in Discord's window procedure (`key`) while one is
//! active. Anything that changes what is shown calls `redraw`.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::{Kind, Out, Ui, F, PLUGINS};

/// The plugin whose settings the Plugins page shows instead of the list (usize::MAX: the list).
pub static OPEN: AtomicUsize = AtomicUsize::new(usize::MAX);

/// What a button does, packed into the number its click closure carries.
#[derive(Clone, Copy)]
enum Click {
    Back,
    Open(usize),
    Choice(usize, usize, usize),
    Action(usize, usize),
    Edit(usize, usize),
    Step(usize, usize, bool),
    Restart,
    Later,
    Media(u8),
    Dismiss(usize),
}

impl Click {
    fn pack(self) -> u64 {
        let (k, p, o, c) = match self {
            Click::Back => (1, 0, 0, 0),
            Click::Open(p) => (2, p, 0, 0),
            Click::Choice(p, o, c) => (3, p, o, c),
            Click::Action(p, o) => (4, p, o, 0),
            Click::Edit(p, o) => (5, p, o, 0),
            Click::Step(p, o, up) => (6, p, o, up as usize),
            Click::Restart => (7, 0, 0, 0),
            Click::Later => (8, 0, 0, 0),
            Click::Media(k) => (9, 0, 0, k as usize),
            Click::Dismiss(id) => (10, id, 0, 0),
        };
        (k as u64) << 48 | (p as u64 & 0xffff) << 32 | (o as u64 & 0xffff) << 16 | (c as u64 & 0xffff)
    }
    fn unpack(v: u64) -> Option<Click> {
        let (p, o, c) = ((v >> 32 & 0xffff) as usize, (v >> 16 & 0xffff) as usize, (v & 0xffff) as usize);
        Some(match v >> 48 {
            1 => Click::Back,
            2 => Click::Open(p),
            3 => Click::Choice(p, o, c),
            4 => Click::Action(p, o),
            5 => Click::Edit(p, o),
            6 => Click::Step(p, o, c != 0),
            7 => Click::Restart,
            8 => Click::Later,
            9 => Click::Media(c as u8),
            10 => Click::Dismiss(p),
            _ => return None,
        })
    }
}

/// Every click on a button made by `button_for` lands here (on Discord's UI thread).
pub fn click(v: u64) {
    // one click can arrive more than once: the same button again within 400 ms is the same click
    static LAST: Mutex<Option<(u64, std::time::Instant)>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|(x, t)| x == v && t.elapsed().as_millis() < 400) {
            // a double-click on a text field selects all of it
            if let (Some(Click::Edit(..)), Some(e)) = (Click::unpack(v), EDIT.lock().unwrap_or_else(|e| e.into_inner()).as_mut()) {
                e.2.select_all();
                redraw();
            }
            return;
        }
        *last = Some((v, std::time::Instant::now()));
    }
    let Some(c) = Click::unpack(v) else { return };
    if let Click::Edit(p, o) = c {
        // the field being typed into: stays open, unsaved
        if EDIT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|e| (e.0, e.1) == (p, o)) {
            return;
        }
    }
    commit_edit();
    match c {
        Click::Back => OPEN.store(usize::MAX, Ordering::Relaxed),
        Click::Open(p) => OPEN.store(p, Ordering::Relaxed),
        Click::Choice(p, o, i) => {
            if let Some((_, value)) = choices(&PLUGINS[p].options[o].kind).get(i) {
                save(p, o, value);
            }
        }
        Click::Action(p, o) => {
            if let Kind::Action(f) = PLUGINS[p].options[o].kind {
                f();
            }
        }
        Click::Edit(p, o) => {
            let value = current(p, o);
            *EDIT.lock().unwrap_or_else(|e| e.into_inner()) = Some((p, o, crate::textedit::TextEdit::new(&value)));
            start_blink();
        }
        Click::Step(p, o, up) => {
            if let Kind::Slider(min, max, step, default, _) = PLUGINS[p].options[o].kind {
                let v: f32 = current(p, o).parse().unwrap_or(default);
                let v = (v + if up { step } else { -step }).clamp(min, max);
                save(p, o, &fmt_num(v));
            }
        }
        Click::Restart => crate::restart_discord(),
        Click::Later => *RESTART.lock().unwrap_or_else(|e| e.into_inner()) = None,
        Click::Media(k) => crate::popup::player::act(k),
        Click::Dismiss(id) => dismiss(id),
    }
    redraw();
}

/// A switch for a plugin option was flipped (see crate::on_switch).
pub fn option_switch(p: usize, o: usize, on: bool) {
    save(p, o, if on { "1" } else { "0" });
    redraw();
}

/// Shows the plugin list again (a click on "Plugins" in the sidebar while a plugin's settings show).
pub fn back_to_list() {
    if OPEN.swap(usize::MAX, Ordering::Relaxed) != usize::MAX {
        redraw();
    }
}

/// Switch slots for options start here (below it: plugin indexes).
pub const OPTION_SLOTS: usize = 1 << 20;

pub fn option_slot(p: usize, o: usize) -> usize {
    OPTION_SLOTS + p * 256 + o
}

fn fmt_num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn key_of(p: usize, o: usize) -> String {
    format!("{}.{}", PLUGINS[p].name, PLUGINS[p].options[o].key)
}

fn current(p: usize, o: usize) -> String {
    crate::option(&key_of(p, o)).unwrap_or_default()
}

fn save(p: usize, o: usize, value: &str) {
    crate::set_option(&key_of(p, o), value);
    let plugin = &PLUGINS[p];
    (plugin.apply)(crate::enabled(plugin.name));
    restart_prompt(&format!("Restart Discord to fully apply your {} settings.", plugin.name));
}

fn choices(k: &Kind) -> &'static [(&'static str, &'static str)] {
    match *k {
        Kind::Choice(items) => items,
        Kind::ChoiceFn(f) => f(),
        _ => &[],
    }
}

/// A &'static copy of `s`: Discord keeps the text and ids it is given. Each distinct string is leaked once.
pub fn intern(s: &str) -> &'static str {
    static SEEN: Mutex<Option<std::collections::HashMap<String, &'static str>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = seen.get_or_insert_with(Default::default);
    if let Some(v) = map.get(s) {
        return v;
    }
    let v: &'static str = Box::leak(s.to_string().into_boxed_str());
    map.insert(s.to_string(), v);
    v
}

/// Makes Discord redraw the page, from where the mouse is (see filterbar::poke).
pub fn redraw() {
    crate::filterbar::poke_here();
}

/// Redraw when the change didn't come from a click (the media player's state): only while the mouse is over
/// Discord, where the posted moves don't disturb anything else.
pub fn redraw_soft() {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(p: *mut [i32; 2]) -> i32;
        fn WindowFromPoint(p: [i32; 2]) -> *mut std::ffi::c_void;
        fn GetAncestor(h: *mut std::ffi::c_void, f: u32) -> *mut std::ffi::c_void;
    }
    let mut p = [0i32; 2];
    unsafe {
        GetCursorPos(&mut p);
        if GetAncestor(WindowFromPoint(p), 2) == crate::dblclick::main_window() {
            redraw();
        }
    }
}

/// A Discord button for the media player's card (k: see popup::player::act).
pub fn media_button(ui: &mut Ui, id: &'static str, label: &'static str, k: u8) -> Out {
    button_for(ui, id, label, false, Click::Media(k))
}

/// An icon-only Discord button for the media player's card.
pub fn media_icon_button(ui: &mut Ui, id: &'static str, icon: &str, k: u8) -> Out {
    let b = ui.icon_button(id, icon, crate::no_click);
    unsafe { crate::click_id_at(b, Click::Media(k).pack()) };
    b
}

// ---- notices: cards stacked in the window's bottom right corner (RelationshipNotifier and the like) ----
//
// Drawn from the user panel's host (the only place Phoxis draws outside its pages): a canvas there reports the host's
// bounds, so the stack can be placed (absolutely) 16px from the window's bottom right, and deferred paints it on top
// of everything. Notices fade in and out.

/// (id, title, text, shown since, leaving since).
static NOTICES: Mutex<Vec<(usize, String, String, std::time::Instant, Option<std::time::Instant>)>> = Mutex::new(Vec::new());
/// Where the notices can be drawn from, in Discord's window (logical px: x, y, w, h): the user panel's host, and the
/// Phoxis settings page (Discord doesn't redraw the panel while Settings is open).
static HOST: Mutex<Option<[f32; 4]>> = Mutex::new(None);
static PAGE: Mutex<Option<[f32; 4]>> = Mutex::new(None);

extern "C" fn host_bounds(_: *mut u8, b: *const [f32; 4], _: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(unsafe { *b });
}
extern "C" fn page_bounds(_: *mut u8, b: *const [f32; 4], _: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
    *PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(unsafe { *b });
}
pub static HOST_BOUNDS: crate::FnOnceVtable = crate::FnOnceVtable { drop: 0, size: 0, align: 1, call: host_bounds };
static PAGE_BOUNDS: crate::FnOnceVtable = crate::FnOnceVtable { drop: 0, size: 0, align: 1, call: page_bounds };

/// For a Phoxis settings page: an empty row holding the notices (placed in the window's corner, painted on top), and
/// a canvas telling where the row is.
pub fn page_notices(ui: &mut Ui) -> Option<Out> {
    let anchor = (*PAGE.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or([0.0; 4]);
    let row = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(row);
        *(st.add(0x1e8) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        // room below the last setting while the restart banner (pinned over the page's bottom) shows
        let room = if RESTART.lock().unwrap_or_else(|e| e.into_inner()).is_some() { 72.0 } else { 0.0 };
        *(st.add(0x1f0) as *mut u64) = crate::px(room);
    }
    let c = ui.canvas(&PAGE_BOUNDS);
    let mut row = ui.child_any(row, c);
    if let Some(stack) = notice_stack_at(ui, crate::popup::player::panel_hsla(), anchor) {
        row = ui.child_any(row, stack);
    }
    if anchor[2] > 0.0 {
        if let Some(banner) = restart_banner(ui, anchor, window_height()) {
            row = ui.child_any(row, banner);
        }
    }
    Some(ui.map(F::AnyEl, row))
}

/// Discord's window height in logical px.
fn window_height() -> f32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetClientRect(h: *mut std::ffi::c_void, r: *mut [i32; 4]) -> i32;
        fn GetDpiForWindow(h: *mut std::ffi::c_void) -> u32;
    }
    let owner = crate::dblclick::main_window();
    let mut r = [0i32; 4];
    unsafe {
        GetClientRect(owner, &mut r);
        r[3] as f32 / (GetDpiForWindow(owner).max(96) as f32 / 96.0)
    }
}

const SLIDE_MS: u128 = 120;

/// Shows a notice in the window's corner for 8 seconds (its close button removes it sooner).
pub fn notice(title: &str, text: &str) {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed) & 0xffff;
    NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push((id, title.to_string(), text.to_string(), std::time::Instant::now(), None));
    animate_notices();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(8));
        dismiss(id);
    });
}

/// Starts a notice's fade out; it is removed once faded.
fn dismiss(id: usize) {
    if let Some(n) = NOTICES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|n| n.0 == id && n.4.is_none()) {
        n.4 = Some(std::time::Instant::now());
    }
    animate_notices();
}

/// Redraws for as long as a notice is sliding in or fading out (frames while it moves, nothing otherwise).
fn animate_notices() {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        loop {
            let moving = {
                let mut n = NOTICES.lock().unwrap_or_else(|e| e.into_inner());
                n.retain(|x| x.4.is_none_or(|t| t.elapsed().as_millis() < SLIDE_MS));
                n.iter().any(|x| x.3.elapsed().as_millis() < SLIDE_MS || x.4.is_some())
            };
            redraw();
            if !moving {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30)); // each frame redraws Discord: few of them
        }
        RUNNING.store(false, Ordering::Relaxed);
    });
}

/// The host's bounds, once known.
pub fn host_bounds_now() -> [f32; 4] {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or([0.0; 4])
}

/// The notices as one element for the host: a column pinned to the window's bottom right, painted on top.
pub fn notice_stack(ui: &mut Ui, bg: [f32; 4]) -> Option<Out> {
    let host = (*HOST.lock().unwrap_or_else(|e| e.into_inner()))?;
    notice_stack_at(ui, bg, host)
}

/// The notices placed from a container at `host` (window coordinates): absolutely, 16px from the window's corner.
fn notice_stack_at(ui: &mut Ui, bg: [f32; 4], host: [f32; 4]) -> Option<Out> {
    #[link(name = "user32")]
    extern "system" {
        fn GetClientRect(h: *mut std::ffi::c_void, r: *mut [i32; 4]) -> i32;
        fn GetDpiForWindow(h: *mut std::ffi::c_void) -> u32;
    }
    let notices = NOTICES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if notices.is_empty() || host[2] == 0.0 {
        return None;
    }
    let owner = crate::dblclick::main_window();
    let mut r = [0i32; 4];
    if owner.is_null() || unsafe { GetClientRect(owner, &mut r) } == 0 {
        return None;
    }
    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    let (win_w, win_h) = (r[2] as f32 / scale, r[3] as f32 / scale);
    let stack = ui.flex(true, 8.0);
    unsafe {
        let st = ui.style(stack);
        *st.add(0x275) = 1; // position: Absolute, from the host's edges to 16px from the window's
        *(st.add(0x1d0) as *mut u64) = crate::px(host[0] + host[2] - win_w + 16.0); // right
        *(st.add(0x1d8) as *mut u64) = crate::px(host[1] + host[3] - win_h + 16.0); // bottom
        *(st.add(0x1e8) as *mut u64) = crate::px(320.0);
    }
    let mut stack = stack;
    for (id, title, text, since, leaving) in &notices {
        // 0..1: sliding in from the right and fading in, then out again
        let t_in = (since.elapsed().as_millis() as f32 / SLIDE_MS as f32).min(1.0);
        let t_out = leaving.map_or(1.0, |t| 1.0 - (t.elapsed().as_millis() as f32 / SLIDE_MS as f32).min(1.0));
        let k = ease(t_in.min(t_out));
        let card = ui.flex(false, 10.0);
        ui.card(card, 1.0);
        unsafe {
            let st = ui.style(card);
            *(st.add(0x158) as *mut [f32; 4]) = bg;
            *st.add(0x279) = 4;
            *(st.add(0x100) as *mut u64) = 1 | (k.to_bits() as u64) << 32; // opacity: fades in and out
        }
        let col = text_col(ui, intern(title), intern(text));
        let card = ui.map2(F::ChildDiv, card, col);
        let close = ui.icon_button(intern(&format!("phoxis-notice-close-{id}")), "XSmall", crate::no_click);
        unsafe { crate::click_id_at(close, Click::Dismiss(*id).pack()) };
        let card = ui.map2(F::ChildButton, card, close);
        stack = ui.map2(F::ChildDiv, stack, card);
    }
    let el = ui.map(F::AnyEl, stack);
    Some(ui.deferred_with(el, 1 << 20)) // above everything, Settings included
}

/// Ease out (cubic): fast, then settling.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

// ---- restart banner ----

static RESTART: Mutex<Option<String>> = Mutex::new(None);

/// Asks to restart Discord: a banner at the top of the Phoxis pages until Restart or Later. A newer text replaces it.
pub fn restart_prompt(text: &str) {
    *RESTART.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_string());
    redraw();
}

/// The banner as a page row, when one is wanted.
/// The banner, pinned 20px above the window's bottom across the page (like Discord's "unsaved changes" bar), so it
/// stays in view however far the page is scrolled. `anchor` is the page's anchor row (see page_notices): only its
/// left edge and width are used, which scrolling doesn't change.
fn restart_banner(ui: &mut Ui, anchor: [f32; 4], win_h: f32) -> Option<Out> {
    let text = RESTART.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let bar = ui.flex(false, 8.0);
    ui.card(bar, 1.0);
    unsafe {
        let st = ui.style(bar);
        *st.add(0x279) = 4; // align_items: Center
        *st.add(0x27c) = 6; // justify_content: SpaceBetween
        *(st.add(0x158) as *mut [f32; 4]) = [0.66, 0.35, 0.2, 1.0]; // solid, a dark blurple (it covers the page)
        *(st.add(0x1e8) as *mut u64) = crate::px(anchor[2]); // as wide as the page
    }
    let t = ui.text(intern(&text));
    let t = ui.map(F::Body, t);
    let bar = ui.map2(F::ChildText, bar, t);
    let buttons = ui.flex(false, 8.0);
    let later = button_for(ui, "phoxis-restart-later", "Later", false, Click::Later);
    let buttons = ui.map2(F::ChildButton, buttons, later);
    let restart = button_for(ui, "phoxis-restart-now", "Restart", true, Click::Restart);
    let buttons = ui.map2(F::ChildButton, buttons, restart);
    let bar = ui.map2(F::ChildDiv, bar, buttons);
    let el = ui.map(F::AnyEl, bar);
    // pinned in the window (not in the scrolled page): 20px above its bottom, at the page's left edge
    let pinned = ui.anchored(el, [anchor[0], win_h - 20.0], 2);
    Some(ui.deferred_with(pinned, 1 << 19)) // over the page, under the notices
}

// ---- text fields ----

/// The option being typed into: (plugin, option, its text being edited).
static EDIT: Mutex<Option<(usize, usize, crate::textedit::TextEdit)>> = Mutex::new(None);
static BLINK: AtomicBool = AtomicBool::new(true);
pub static SWALLOW_UP: AtomicBool = AtomicBool::new(false);

fn start_blink() {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        while EDIT.lock().map(|e| e.is_some()).unwrap_or(false) {
            BLINK.fetch_xor(true, Ordering::Relaxed);
            redraw();
            std::thread::sleep(std::time::Duration::from_millis(530));
        }
        RUNNING.store(false, Ordering::Relaxed);
    });
}

/// Saves the field being typed into, if any.
fn commit_edit() {
    let e = EDIT.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((p, o, edit)) = e {
        let text = edit.string();
        if text != current(p, o) {
            save(p, o, text.trim());
        }
    }
}

/// Discord's window messages while a field is active; true when handled (Discord must not see it).
/// What a key did to a text being typed into.
pub enum Keyed {
    /// changed, or the caret moved: redraw
    Edited,
    /// Enter: keep it
    Commit,
    /// Escape: leave it
    Cancel,
    /// not for the field: Discord gets it
    Pass,
}

/// The keys every Phoxis text field shares: typing, Backspace / Delete, the arrows, Home / End (Shift selects),
/// Ctrl+A / C / X / V, Enter and Escape. `number` fields only take digits.
pub fn edit_key(edit: &mut crate::textedit::TextEdit, msg: u32, wp: usize, number: bool) -> Keyed {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyState(k: i32) -> i16;
    }
    let digits = |s: String| if number { s.chars().filter(char::is_ascii_digit).collect() } else { s };
    match msg {
        0x0100 => {
            // WM_KEYDOWN: moving, selecting, the clipboard (typing itself comes as WM_CHAR)
            let ctrl = unsafe { GetKeyState(0x11) } < 0;
            let shift = unsafe { GetKeyState(0x10) } < 0;
            match (wp, ctrl) {
                (0x25, _) => edit.left(shift),
                (0x27, _) => edit.right(shift),
                (0x24, _) => edit.move_to(0, shift),
                (0x23, _) => { let n = edit.text.len(); edit.move_to(n, shift) }
                (0x2e, _) => edit.delete(),
                (0x41, true) => edit.select_all(),
                (0x43, true) => clipboard_set(&edit.selected()),
                (0x58, true) => {
                    clipboard_set(&edit.selected());
                    if edit.selection().is_some() {
                        edit.backspace();
                    }
                }
                (0x56, true) => edit.insert(&digits(clipboard_get())),
                (0x1b, _) => return Keyed::Cancel,
                (0x0d, _) => return Keyed::Commit,
                // anything else goes on: Windows turns it into the typed character (WM_CHAR)
                _ => return Keyed::Pass,
            }
            Keyed::Edited
        }
        0x0102 => {
            match wp {
                8 => edit.backspace(),
                0x1b => return Keyed::Cancel,
                0x0d => return Keyed::Commit,
                c if c >= 0x20 => {
                    if let Some(ch) = char::from_u32(c as u32) {
                        edit.insert(&digits(ch.to_string()));
                    }
                }
                _ => {} // control characters (Ctrl+A ...): handled as key-downs
            }
            Keyed::Edited
        }
        _ => Keyed::Pass,
    }
}

/// Discord's window messages while a field is active; true when handled (Discord must not see it).
pub fn key(msg: u32, wp: usize) -> bool {
    // the key-up of the Enter or Escape that ended typing: Discord would close Settings on Escape
    if msg == 0x0101 && matches!(wp, 0x0d | 0x1b) && SWALLOW_UP.swap(false, Ordering::Relaxed) {
        return true;
    }
    let mut e = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let Some((p, o, edit)) = e.as_mut() else { return false };
    match msg {
        0x0201 | 0x0204 => {
            // a click on the field itself keeps it open: its second click of a double-click selects all, in `click`
            if msg == 0x0201 && HOVER_FIELD.load(Ordering::Relaxed) == *p * 256 + *o {
                return false;
            }
            // a click elsewhere saves it (a click on a button saves first too, in `click`)
            drop(e);
            commit_edit();
            redraw();
            false
        }
        0x0100 | 0x0102 => {
            let number = matches!(PLUGINS[*p].options[*o].kind, Kind::Number(_));
            match edit_key(edit, msg, wp, number) {
                Keyed::Pass => return false,
                Keyed::Edited => BLINK.store(true, Ordering::Relaxed),
                Keyed::Cancel => *e = None, // keep what was saved
                Keyed::Commit => {
                    drop(e);
                    commit_edit();
                }
            }
            if matches!(wp, 0x0d | 0x1b) {
                SWALLOW_UP.store(true, Ordering::Relaxed); // its key-up is swallowed too
            }
            redraw();
            true
        }
        0x0101 | 0x0104 | 0x0105 => true,
        _ => false,
    }
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(h: *mut std::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(f: u32) -> *mut std::ffi::c_void;
    fn SetClipboardData(f: u32, h: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(f: u32, n: usize) -> *mut std::ffi::c_void;
    fn GlobalLock(h: *mut std::ffi::c_void) -> *mut u16;
    fn GlobalUnlock(h: *mut std::ffi::c_void) -> i32;
}

/// The clipboard's text (CF_UNICODETEXT), or nothing.
fn clipboard_get() -> String {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return String::new();
        }
        let h = GetClipboardData(13);
        let mut out = String::new();
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) };
        if !p.is_null() {
            let n = (0..).take_while(|&i| *p.add(i) != 0).count();
            out = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            GlobalUnlock(h);
        }
        CloseClipboard();
        out
    }
}

/// Puts `s` on the clipboard (nothing for an empty selection).
fn clipboard_set(s: &str) {
    if s.is_empty() {
        return;
    }
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(2, w.len() * 2); // GMEM_MOVEABLE; the clipboard owns it once set
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) };
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            GlobalUnlock(h);
            SetClipboardData(13, h);
        }
        CloseClipboard();
    }
}

// ---- drawing ----

/// A Discord button whose click runs `click(c)`.
fn button_for(ui: &mut Ui, id: &'static str, label: &'static str, primary: bool, c: Click) -> Out {
    let b = ui.button(id, label, primary, crate::no_click);
    unsafe { crate::click_id_at(b, c.pack()) };
    b
}

/// The settings of plugin `p` as page rows: a back button, the plugin's card, then one card per option.
pub fn settings_rows(ui: &mut Ui, p: usize, plugin_switch: Out) -> Vec<Out> {
    let plugin = &PLUGINS[p];
    let mut rows = vec![];
    // header: back, the plugin's name and description, its switch
    let head = ui.flex(false, 12.0);
    ui.card(head, 1.0);
    unsafe {
        let st = ui.style(head);
        *st.add(0x279) = 4; // align_items: Center
    }
    let back = ui.icon_button("phoxis-settings-back", "ArrowSmallLeft", crate::no_click);
    unsafe { crate::click_id_at(back, Click::Back.pack()) };
    let head = ui.map2(F::ChildButton, head, back);
    let col = text_col(ui, plugin.name, plugin.description);
    let head = ui.map2(F::ChildDiv, head, col);
    ui.child_el(head, plugin_switch);
    rows.push(ui.map(F::AnyEl, head));
    if plugin.options.is_empty() {
        rows.push(ui.label("This plugin has no settings: turn it on or off with its switch."));
        return rows;
    }
    rows.push(ui.label("SETTINGS"));
    // every option in one card, a thin line between them (as Discord's own settings)
    let mut group = ui.flex(true, 0.0);
    ui.card(group, 1.0);
    unsafe {
        let st = ui.style(group);
        for (o, v) in [(0x198, 4.0), (0x1a8, 4.0)] {
            *(st.add(o) as *mut u64) = crate::px(v);
        }
    }
    for (o, opt) in plugin.options.iter().enumerate() {
        let (title, desc) = opt.label.split_once('\n').unwrap_or((opt.label, ""));
        let id = |what: &str| intern(&format!("phoxis-opt-{}-{}-{what}", plugin.name, opt.key));
        let value = current(p, o);
        if o > 0 {
            let line = ui.flex(false, 0.0);
            unsafe {
                let st = ui.style(line);
                *(st.add(0x1e8) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
                *(st.add(0x1f0) as *mut u64) = crate::px(1.0);
                let bg = st.add(0x150);
                std::ptr::write_bytes(bg, 0, 0x48);
                *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.12];
            }
            group = ui.map2(F::ChildDiv, group, line);
        }
        let row = match opt.kind {
            Kind::Toggle(default) => {
                let on = if value.is_empty() { default } else { value == "1" };
                let sw = ui.switch(id("switch"), on, option_slot(p, o));
                inline_row(ui, title, desc, Control::El(sw))
            }
            Kind::Action(_) => {
                let b = button_for(ui, id("run"), title, false, Click::Action(p, o));
                inline_row(ui, title, desc, Control::Button(b))
            }
            Kind::Slider(min, max, _, default, unit) => {
                let v: f32 = value.parse().unwrap_or(default);
                let el = slider(ui, p, o, (min, max), v.clamp(min, max), unit);
                inline_row(ui, title, desc, Control::El(el))
            }
            Kind::Choice(_) | Kind::ChoiceFn(_) => {
                let items = choices(&opt.kind);
                let mut list = ui.flex(false, 6.0);
                unsafe { *ui.style(list).add(0x276) = 1 }; // flex_wrap: Wrap
                for (i, (label, v)) in items.iter().enumerate() {
                    let selected = *v == value || (value.is_empty() && i == 0);
                    let b = button_for(ui, intern(&format!("{}-{i}", id("choice"))), label, selected, Click::Choice(p, o, i));
                    list = ui.map2(F::ChildButton, list, b);
                }
                stacked_row(ui, title, desc, list)
            }
            Kind::Text(hint) | Kind::Number(hint) => {
                let editing = EDIT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|e| e.0 == p && e.1 == o).map(|e| e.2.clone());
                let f = field(ui, id("field"), editing, &value, hint, Click::Edit(p, o), p * 256 + o);
                stacked_row(ui, title, desc, f)
            }
        };
        group = ui.map2(F::ChildDiv, group, row);
    }
    rows.push(ui.map(F::AnyEl, group));
    rows
}

/// Title over a muted description, taking the room left beside a control.
fn text_col(ui: &mut Ui, title: &'static str, desc: &'static str) -> Out {
    let (t, d) = (ui.text(title), ui.text(desc));
    let col = ui.map2(F::TextCol, t, d);
    unsafe {
        let st = ui.style(col);
        *(st.add(0x1e8) as *mut u64) = 3; // width: auto
        *(st.add(0xf0) as *mut u64) = 0x3f80_0000_0000_0001; // flex_grow: 1
        *(st.add(0xf8) as *mut u64) = 0x3f80_0000_0000_0001; // flex_shrink: 1
    }
    col
}

/// An option row: title and description, the control on the right.
fn inline_row(ui: &mut Ui, title: &'static str, desc: &'static str, control: Control) -> Out {
    let row = ui.flex(false, 16.0);
    unsafe {
        let st = ui.style(row);
        *st.add(0x279) = 4;
        for (o, v) in [(0x198, 10.0), (0x1a8, 10.0)] {
            *(st.add(o) as *mut u64) = crate::px(v);
        }
    }
    let col = text_col(ui, title, desc);
    let row = ui.map2(F::ChildDiv, row, col);
    match control {
        Control::El(el) => {
            ui.child_el(row, el);
            row
        }
        Control::Button(b) => ui.map2(F::ChildButton, row, b),
    }
}

/// An option row: title and description over `below` (choices, a text field).
fn stacked_row(ui: &mut Ui, title: &'static str, desc: &'static str, below: Out) -> Out {
    let row = ui.flex(true, 8.0);
    unsafe {
        let st = ui.style(row);
        for (o, v) in [(0x198, 10.0), (0x1a8, 12.0)] {
            *(st.add(o) as *mut u64) = crate::px(v);
        }
    }
    // a plain column here: text_col grows and shrinks along the row's (vertical) axis, which squeezed it to one letter
    let (t, d) = (ui.text(title), ui.text(desc));
    let col = ui.map2(F::TextCol, t, d);
    unsafe { *(ui.style(col).add(0x1e8) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2 }; // width: 100%
    let row = ui.map2(F::ChildDiv, row, col);
    ui.map2(F::ChildDiv, row, below)
}

// ---- settings sliders: a thin line dragged with the mouse (as the media player's), the value beside it ----

/// Each slider's bounds in Discord's window (logical px) by key (plugin * 256 + option), with when they were drawn.
static SLIDERS: Mutex<Vec<(usize, [f32; 4], std::time::Instant)>> = Mutex::new(Vec::new());
/// The slider being dragged (usize::MAX: none) and its value meanwhile (f32 bits).
static SDRAG: AtomicUsize = AtomicUsize::new(usize::MAX);
static SDRAG_V: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

extern "C" fn slider_bounds(data: *mut u8, b: *const [f32; 4], _: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
    let key = unsafe { *(data as *const u32) } as usize;
    let mut s = SLIDERS.lock().unwrap_or_else(|e| e.into_inner());
    s.retain(|x| x.0 != key);
    s.push((key, unsafe { *b }, std::time::Instant::now()));
}
static SLIDER_BOUNDS: crate::FnOnceVtable = crate::FnOnceVtable { drop: 0, size: 4, align: 4, call: slider_bounds };

fn slider(ui: &mut Ui, p: usize, o: usize, (min, max): (f32, f32), v: f32, unit: &str) -> Out {
    let key = p * 256 + o;
    let v = if SDRAG.load(Ordering::Relaxed) == key { f32::from_bits(SDRAG_V.load(Ordering::Relaxed)) } else { v };
    let frac = if max > min { (v - min) / (max - min) } else { 0.0 };
    let pressed = SDRAG.load(Ordering::Relaxed) == key;
    let box_ = ui.flex(false, 10.0);
    unsafe { *ui.style(box_).add(0x279) = 4 };
    let outer = ui.flex(false, 0.0);
    let h = if pressed { 8.0 } else { 4.0 };
    unsafe {
        let st = ui.style(outer);
        *(st.add(0x1e8) as *mut u64) = crate::px(160.0);
        *(st.add(0x1f0) as *mut u64) = crate::px(16.0);
        *st.add(0x279) = 4;
    }
    let track = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(track);
        *(st.add(0x1e8) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        *(st.add(0x1f0) as *mut u64) = crate::px(h);
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(h / 2.0);
        }
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.3];
    }
    let fill = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(fill);
        *(st.add(0x1e8) as *mut u64) = (frac.clamp(0.0, 1.0).to_bits() as u64) << 32 | 2;
        *(st.add(0x1f0) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(h / 2.0);
        }
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        *(bg.add(8) as *mut [f32; 4]) = [0.66, 0.8, 0.65, 1.0]; // blurple
    }
    let track = ui.map2(F::ChildDiv, track, fill);
    let outer = ui.map2(F::ChildDiv, outer, track);
    // the canvas tells where the slider is; its key lives in memory Discord frees after the call
    let alloc: extern "C" fn(usize, usize) -> *mut u32 = unsafe { std::mem::transmute(crate::alloc_fn()) };
    let data = alloc(4, 4);
    let outer = if data.is_null() {
        outer
    } else {
        unsafe { *data = key as u32 };
        let c = ui.canvas_with(&SLIDER_BOUNDS, data as usize);
        ui.child_any(outer, c)
    };
    // an invisible full-size button: the hand cursor, and a hover Discord redraws on
    let cover = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(cover);
        *st.add(0x275) = 1;
        for k in 0..4 {
            *(st.add(0x1c8 + 8 * k) as *mut u64) = crate::px(0.0);
        }
        for o in [0x1e8, 0x1f0] {
            *(st.add(o) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        }
        *st.add(0x270) = 2;
        *st.add(0x271) = 2;
        *(st.add(0x100) as *mut u64) = 1; // opacity 0
    }
    let b = button_for(ui, intern(&format!("phoxis-slider-{key}")), crate::SPACES, false, Click::Media(99));
    unsafe { crate::set_variant(b, 9) };
    let cover = ui.map2(F::ChildButton, cover, b);
    let outer = ui.map2(F::ChildDiv, outer, cover);
    let box_ = ui.map2(F::ChildDiv, box_, outer);
    let t = ui.text(intern(&format!("{}{unit}", fmt_num(v))));
    let t = ui.map(F::Body, t);
    let value = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(value);
        *(st.add(0x1e8) as *mut u64) = crate::px(48.0);
        *(st.add(0xf8) as *mut u64) = 1;
    }
    let value = ui.map2(F::ChildText, value, t);
    let box_ = ui.map2(F::ChildDiv, box_, value);
    ui.map(F::AnyEl, box_)
}

/// Field bounds share the sliders' list, their keys marked with this bit.
const FIELD_KEY: usize = 1 << 16;
/// The text field under the mouse (its key), for its hover look; usize::MAX: none.
static HOVER_FIELD: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Whether a settings slider is being dragged.
pub fn dragging() -> bool {
    SDRAG.load(Ordering::Relaxed) != usize::MAX
}

/// Discord's mouse messages: pressing and dragging the settings sliders (never swallowed).
pub fn mouse(msg: u32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(p: *mut [i32; 2]) -> i32;
        fn ScreenToClient(h: *mut std::ffi::c_void, p: *mut [i32; 2]) -> i32;
        fn ClientToScreen(h: *mut std::ffi::c_void, p: *mut [i32; 2]) -> i32;
        fn GetDpiForWindow(h: *mut std::ffi::c_void) -> u32;
        fn GetAsyncKeyState(k: i32) -> i16;
    }
    let owner = crate::dblclick::main_window();
    let mut c = [0i32; 2];
    if owner.is_null() || unsafe { GetCursorPos(&mut c) } == 0 || unsafe { ScreenToClient(owner, &mut c) } == 0 {
        return;
    }
    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    let (x, y) = (c[0] as f32 / scale, c[1] as f32 / scale);
    // a text field's hover look
    if msg == 0x0200 {
        let over = SLIDERS.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .find(|(k, r, t)| k & FIELD_KEY != 0 && t.elapsed().as_secs() < 2 && x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .map_or(usize::MAX, |s| s.0 & !FIELD_KEY);
        if HOVER_FIELD.swap(over, Ordering::Relaxed) != over {
            redraw();
        }
    }
    let mut key = SDRAG.load(Ordering::Relaxed);
    if msg == 0x0201 && key == usize::MAX {
        // only sliders drawn just now (the Plugins page is showing them)
        let hit = SLIDERS.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .find(|(k, r, t)| k & FIELD_KEY == 0 && t.elapsed().as_secs() < 2 && x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|s| s.0);
        let Some(k) = hit else { return };
        SDRAG.store(k, Ordering::Relaxed);
        key = k;
        std::thread::spawn(|| {
            while dragging() {
                std::thread::sleep(std::time::Duration::from_millis(30));
                if unsafe { GetAsyncKeyState(1) } >= 0 {
                    release();
                }
            }
        });
    }
    if key == usize::MAX {
        return;
    }
    if msg == 0x0202 {
        return release();
    }
    let Some(r) = SLIDERS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.0 == key).map(|s| s.1) else { return };
    let (p, o) = (key / 256, key % 256);
    let Kind::Slider(min, max, step, _, _) = PLUGINS[p].options[o].kind else { return };
    let frac = ((x - r[0]) / r[2].max(1.0)).clamp(0.0, 1.0);
    let v = (min + frac * (max - min)) / step;
    let v = (v.round() * step).clamp(min, max);
    if SDRAG_V.swap(v.to_bits(), Ordering::Relaxed) != v.to_bits() || msg == 0x0201 {
        let mut on = [((r[0] + r[2] / 2.0) * scale) as i32, ((r[1] + r[3] / 2.0) * scale) as i32];
        let mut off = [((r[0] + r[2] + 4.0) * scale) as i32, on[1]];
        unsafe {
            ClientToScreen(owner, &mut on);
            ClientToScreen(owner, &mut off);
        }
        crate::filterbar::poke_between(on, off);
    }
}

/// Ends a slider drag: the value shown is saved.
fn release() {
    let key = SDRAG.swap(usize::MAX, Ordering::Relaxed);
    if key == usize::MAX {
        return;
    }
    save(key / 256, key % 256, &fmt_num(f32::from_bits(SDRAG_V.load(Ordering::Relaxed))));
    redraw();
}

pub(crate) enum Control {
    El(Out),
    Button(Out),
}

/// A text field (a div): a darker box with the value (or the hint, greyed), and a caret while it is being typed into.
/// The text being typed into, as children of `f`: before / in (highlighted) / after the selection, with the caret: a
/// thin bar with no width of its own (negative margins), so blinking moves nothing; its height also keeps an empty
/// field from shrinking.
pub fn edit_spans(ui: &mut Ui, mut f: Out, e: &crate::textedit::TextEdit, blink: bool) -> Out {
    let (a, b) = e.selection().unwrap_or((e.caret, e.caret));
    let part = |r: std::ops::Range<usize>| e.text[r].iter().collect::<String>();
    for (k, s) in [part(0..a), part(a..b), part(b..e.text.len())].into_iter().enumerate() {
        if k == 1 && e.selection().is_none() {
            // the caret: a thin bar with no width of its own (negative margins), so blinking moves nothing;
            // its height also keeps an empty field from shrinking
            let bar = ui.flex(false, 0.0);
            unsafe {
                let st = ui.style(bar);
                *(st.add(0x1e8) as *mut u64) = crate::px(2.0);
                *(st.add(0x1f0) as *mut u64) = crate::px(18.0);
                *(st.add(0x220) as *mut u64) = crate::px(-1.0);
                *(st.add(0x230) as *mut u64) = crate::px(-1.0);
                let bg = st.add(0x150);
                std::ptr::write_bytes(bg, 0, 0x48);
                let on = if blink { 1.0 } else { 0.0 };
                let l = if crate::theme::light() { 0.1 } else { 0.95 };
                *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, l, on];
            }
            f = ui.map2(F::ChildDiv, f, bar);
        }
        if s.is_empty() {
            continue;
        }
        let t = ui.text(intern(&s));
        let t = ui.map(F::Body, t);
        if k == 1 {
            let sel = ui.flex(false, 0.0);
            unsafe {
                let st = ui.style(sel);
                let bg = st.add(0x150);
                std::ptr::write_bytes(bg, 0, 0x48);
                *(bg.add(8) as *mut [f32; 4]) = [0.66, 0.8, 0.65, 0.55]; // selection: blurple
                for k in 0..4 {
                    *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(2.0);
                }
            }
            let sel = ui.map2(F::ChildText, sel, t);
            f = ui.map2(F::ChildDiv, f, sel);
        } else {
            f = ui.map2(F::ChildText, f, t);
        }
    }
    f
}

fn field(ui: &mut Ui, id: &'static str, editing: Option<crate::textedit::TextEdit>, value: &str, hint: &'static str, on: Click, key: usize) -> Out {
    let f = ui.flex(false, 0.0);
    let hovered = HOVER_FIELD.load(Ordering::Relaxed) == key;
    unsafe {
        let st = ui.style(f);
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        // darker while typing, a lighter box under the mouse
        let c = if editing.is_some() { [0.0, 0.0, 0.0, 0.26] } else if hovered { [0.0, 0.0, 1.0, 0.06] } else { [0.0, 0.0, 0.0, 0.14] };
        *(bg.add(8) as *mut [f32; 4]) = c;
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(6.0);
        }
        for (o, v) in [(0x198, 9.0), (0x1a0, 12.0), (0x1a8, 9.0), (0x1b0, 12.0)] {
            *(st.add(o) as *mut u64) = crate::px(v);
        }
        *st.add(0x279) = 4;
        *st.add(0x270) = 2; // overflow hidden: the click target stays inside
        *st.add(0x271) = 2;
    }
    let mut f = f;
    match &editing {
        Some(e) => {
            f = edit_spans(ui, f, e, BLINK.load(Ordering::Relaxed));
        }
        None => {
            let t = ui.text(if value.is_empty() { hint } else { intern(value) });
            let t = ui.map(F::Body, t);
            f = ui.map2(F::ChildText, f, t);
        }
    }
    // where the field is, for its hover look
    let alloc: extern "C" fn(usize, usize) -> *mut u32 = unsafe { std::mem::transmute(crate::alloc_fn()) };
    let data = alloc(4, 4);
    if !data.is_null() {
        unsafe { *data = (key | FIELD_KEY) as u32 };
        let c = ui.canvas_with(&SLIDER_BOUNDS, data as usize);
        f = ui.child_any(f, c);
    }
    // a transparent button over the whole box: clicking anywhere in it starts typing (as the plugin search)
    let cover = ui.flex(false, 0.0);
    unsafe {
        let st = ui.style(cover);
        *st.add(0x275) = 1; // position: Absolute
        for k in 0..4 {
            *(st.add(0x1c8 + 8 * k) as *mut u64) = crate::px(0.0);
        }
        for o in [0x1e8, 0x1f0] {
            *(st.add(o) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        }
        *st.add(0x270) = 2; // overflow: Hidden (the label runs past it)
        *st.add(0x271) = 2;
        *(st.add(0x100) as *mut u64) = 1; // opacity 0: no half-width hover box, still clickable
    }
    // a label of spaces as wide as the widest field: the button covers it all
    let b = button_for(ui, id, intern(&crate::SPACES.repeat(3)), false, on);
    unsafe { crate::set_variant(b, 9) };
    let cover = ui.map2(F::ChildButton, cover, b);
    ui.map2(F::ChildDiv, f, cover) // a div: the caller adds it with ChildDiv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_round_trip() {
        for c in [Click::Back, Click::Open(7), Click::Choice(3, 2, 9), Click::Step(1, 4, true), Click::Later, Click::Media(5), Click::Dismiss(12)] {
            assert_eq!(Click::unpack(c.pack()).map(Click::pack), Some(c.pack()));
        }
        assert!(Click::unpack(0).is_none());
    }
}
