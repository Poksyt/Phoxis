//! GameActivityToggle: a button left of the mic button in Discord's user panel (bottom left).
//! It switches `GameActivityToggle.hidden`; while that is on, frames.rs removes detected games (activity type 0)
//! from the presence frames Phoenix sends, so nobody sees what you play. Custom status stays.
//!
//! The installer redirects the `row.child(deafen_button)` call in the user panel's render function to a stub that
//! runs `phoxis_page(row, PAGE_PANEL)`; `panel_button` adds one more child to that row.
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

extern "C" fn toggle(_window: *mut c_void, _app: *mut c_void) {
    let now = !hidden();
    crate::set_option(KEY, if now { "1" } else { "0" });
    crate::log(&format!("GameActivityToggle: game activity hidden = {now}"));
}

/// Adds the button to `row`, the user panel's button row (a Discord div, as the stub passes it).
/// Returns the row to continue with: Discord's `row.child(el)` consumes the row and returns it (moved, in 2.0.101652).
pub fn panel_button(row: *mut u8) -> *mut u8 {
    // shortcut: no panel button on 2.0.101652+: its row holds Rc-boxed leyline nodes, and `child` there is compiled for
    // the mute group's type, so passing a GPUI element corrupts the heap; needs that node type's own builder.
    if row.is_null() || !crate::enabled("GameActivityToggle") || true {
        return row;
    }
    type Out = *mut u8;
    let off = hidden();
    let mut ui = crate::Ui(Vec::with_capacity(8));
    let id = "phoxis-game-activity";
    // the label is the accessible name; it says what a click does
    let label = ui.text(if off { "Enable Game Activity" } else { "Disable Game Activity" });
    let b = ui.buf();
    let el = ui.buf();
    unsafe {
        let button: extern "C" fn(Out, *const u8, usize, Out) = std::mem::transmute(at(F::Button));
        button(b, id.as_ptr(), id.len(), label);
        *b.add(0x32c) = if off { 3 } else { 8 }; // variant: CriticalSecondary (red) when off, IconOnly when on
        *(b.add(0x312) as *mut u16) = crate::icon(ICON_GAME_CONTROLLER);
        *b.add(0x314) = 1; // icon only
        crate::on_click_of(b, toggle);
        // Button -> AnyElement (the first call of Discord's `div.child(button)`), then the user panel's own `row.child(el)`
        let button_el: extern "C" fn(Out, Out, usize) = std::mem::transmute(at(F::ButtonEl));
        button_el(el, b, at(F::Loc1));
        let child: extern "C" fn(*mut u8, Out) -> *mut u8 = std::mem::transmute(at(F::PanelChild));
        child(row, el)
    }
}
