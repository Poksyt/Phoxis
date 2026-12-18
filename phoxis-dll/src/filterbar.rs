//! The Plugins page's search field and Show All / Enabled / Disabled dropdown.
//! Phoenix's own text inputs need a state object we can't create yet, so the search field is a text button: clicking it
//! sends what you type to the field (captured in Discord's window procedure) until Enter, Escape or a click elsewhere. The dropdown is a Discord
//! button that opens a (dark) native menu. Both change state read by the page; `poke` makes Discord redraw it.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use crate::native::Keyed;
use crate::textedit::TextEdit;

fn query_text() -> String {
    QUERY.lock().map(|q| q.string()).unwrap_or_default()
}

type Hwnd = *mut c_void;

/// Which plugins the Plugins page shows: 0 all, 1 enabled, 2 disabled.
pub static FILTER: AtomicU8 = AtomicU8::new(0);
pub static FILTERS: [&str; 3] = ["Show All", "Enabled", "Disabled"];
static QUERY: Mutex<TextEdit> = Mutex::new(TextEdit { text: Vec::new(), caret: 0, anchor: None });

/// The search text, lower-cased.
pub fn query() -> String {
    QUERY.lock().map(|q| q.string().to_lowercase()).unwrap_or_default()
}

/// The search text with its caret and selection, while it is typed into (drawn by native::edit_spans).
pub fn editing() -> Option<(TextEdit, bool)> {
    ACTIVE.load(Ordering::Relaxed).then(|| (QUERY.lock().unwrap_or_else(|e| e.into_inner()).clone(), BLINK.load(Ordering::Relaxed)))
}

/// What the search field shows when it isn't typed into: the query, or the placeholder. Leaked once per change:
/// Discord keeps &'static str.
pub fn shown() -> (&'static str, bool) {
    static LAST: Mutex<(String, &'static str)> = Mutex::new((String::new(), ""));
    let q = query_text();
    if q.is_empty() {
        return ("Search for a plugin...", true);
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.0 != q {
        *last = (q.clone(), Box::leak(q.into_boxed_str()));
    }
    (last.1, false)
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn ScreenToClient(h: Hwnd, p: *mut [i32; 2]) -> i32;
    fn PostMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> i32;
}

/// Where the search field's / dropdown's button was clicked (screen coordinates).
static AT: Mutex<[i32; 2]> = Mutex::new([0, 0]);

/// Makes Discord redraw the page. Discord redraws when hover changes, so this moves its idea of the mouse onto the
/// button that was clicked and off it again (posted mouse moves; the real pointer doesn't move).
pub fn poke() {
    let main = crate::dblclick::main_window();
    if main.is_null() {
        return;
    }
    let p = *AT.lock().unwrap_or_else(|e| e.into_inner());
    poke_between(p, [p[0], p[1] - 60]);
}

/// Marks Phoxis's own posted mouse moves in wParam (Windows' MK_ flags use the low bits): dblclick.rs passes these on
/// while a drag hides the real ones from Discord.
pub const POKE: usize = 1 << 31;

/// Makes Discord redraw: its idea of the mouse goes on `on` (an element with a hover look), off to `off`, back, and
/// then to where the mouse really is (screen points), so the hover changes and Discord's last mouse position is right.
/// While a bar is dragged it stays on `on` instead, so Discord doesn't hover (and set the cursor for) whatever is under
/// the pointer. The held buttons go along, so a drag in progress isn't cut short.
pub fn poke_between(on: [i32; 2], off: [i32; 2]) {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(k: i32) -> i16;
    }
    let main = crate::dblclick::main_window();
    if main.is_null() {
        return;
    }
    let mut real = [0i32; 2];
    unsafe { GetCursorPos(&mut real) };
    let buttons = if unsafe { GetAsyncKeyState(1) } < 0 { 1 } else { 0 }; // MK_LBUTTON
    let last = if crate::dblclick::dragging() { on } else { real };
    for mut p in [on, off, on, last] {
        unsafe {
            ScreenToClient(main, &mut p);
            PostMessageW(main, 0x0200, buttons | POKE, ((p[1] as isize & 0xffff) << 16) | (p[0] as isize & 0xffff));
        }
    }
}

/// `poke` from where the mouse is now (after a click on any Phoxis button).
pub fn poke_here() {
    let mut p = [0i32; 2];
    unsafe { GetCursorPos(&mut p) };
    *AT.lock().unwrap_or_else(|e| e.into_inner()) = p;
    poke();
}

/// The dropdown's click handler: Discord-style menu of the three filters under the button.
pub extern "C" fn menu(_: *mut c_void, _: *mut c_void) {
    let mut p = [0i32; 2];
    unsafe { GetCursorPos(&mut p) };
    *AT.lock().unwrap_or_else(|e| e.into_inner()) = p;
    std::thread::spawn(move || {
        if let Some(k) = crate::popup::dropdown(&FILTERS, FILTER.load(Ordering::Relaxed) as usize, p) {
            FILTER.store(k as u8, Ordering::Relaxed);
            poke();
        }
    });
}

/// While true, typing goes to the search field (see `key`), not to Discord.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);

/// The search field's click handler: start typing into it.
pub extern "C" fn search(_: *mut c_void, _: *mut c_void) {
    let mut p = [0i32; 2];
    unsafe { GetCursorPos(&mut p) };
    *AT.lock().unwrap_or_else(|e| e.into_inner()) = p;
    // a second click within 400 ms (a double-click) selects all of it
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed().as_millis() < 400) {
        QUERY.lock().unwrap_or_else(|e| e.into_inner()).select_all();
    }
    *last = Some(std::time::Instant::now());
    drop(last);
    if !ACTIVE.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| {
            while ACTIVE.load(Ordering::Relaxed) {
                BLINK.fetch_xor(true, Ordering::Relaxed);
                poke();
                std::thread::sleep(std::time::Duration::from_millis(530));
            }
        });
    }
    BLINK.store(true, Ordering::Relaxed);
    poke();
}

/// Caret shown (it blinks while typing).
static BLINK: AtomicBool = AtomicBool::new(true);

/// Keyboard and mouse messages of Discord's window while the field is active. True: handled, Discord must not see it.
pub fn key(msg: u32, wp: usize) -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    match msg {
        0x0201 | 0x0204 => {
            // a click anywhere ends typing (a click on the field starts it again)
            ACTIVE.store(false, Ordering::Relaxed);
            poke();
            false
        }
        0x0100 | 0x0102 => {
            let mut q = QUERY.lock().unwrap_or_else(|e| e.into_inner());
            match crate::native::edit_key(&mut q, msg, wp, false) {
                Keyed::Pass => return false,
                Keyed::Edited => BLINK.store(true, Ordering::Relaxed), // typing shows the caret
                end => {
                    if matches!(end, Keyed::Cancel) {
                        *q = TextEdit::default(); // Escape clears the search
                    }
                    ACTIVE.store(false, Ordering::Relaxed);
                    crate::native::SWALLOW_UP.store(true, Ordering::Relaxed); // its key-up would close Settings
                }
            }
            drop(q);
            poke();
            true
        }
        0x0101 | 0x0104 | 0x0105 => true,
        _ => false,
    }
}
