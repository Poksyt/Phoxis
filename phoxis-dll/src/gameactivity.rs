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

pub extern "C" fn toggle(_window: *mut c_void, _app: *mut c_void) {
    let now = !hidden();
    crate::set_option(KEY, if now { "1" } else { "0" });
    crate::log(&format!("GameActivityToggle: game activity hidden = {now}"));
    crate::filterbar::poke(); // redraw, so the icon changes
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

pub fn panel_button(row: *mut u8) -> *mut u8 {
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
        *(st.add(0x218) as *mut u64) = crate::px(6.0); // margin-top (the row centres the margin box): level with the mic
        if off {
            *(st.add(0x88) as *mut u32) = 1; // text color: Some(red)
            *(st.add(0x8c) as *mut [f32; 4]) = [0.0, 0.8, 0.6, 1.0];
        }
        let leaf = IconLeaf { kind: 6, size: 20.0, zero: [0; 16], id: crate::icon(ICON_GAME_CONTROLLER), one: 1 };
        node = icon_child(node, &leaf);
        child(row, node)
    }
}
