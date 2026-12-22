//! The colour behind the user panel, read off the screen, for what Phoxis draws there (GameActivityToggle's button,
//! MediaPlayer's card). Discord has many themes (light, dark, Nitro gradients), so the colour actually shown is used.
//! Read when the panel is first found and in the seconds after, and again only when Discord's settings change (the
//! theme is one of them).
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

/// 0x00BBGGRR, or u32::MAX while unknown.
static COLOR: AtomicU32 = AtomicU32::new(u32::MAX);

/// The panel's colour (0x00BBGGRR), read now if it isn't known yet.
pub fn panel_color() -> Option<u32> {
    match COLOR.load(Ordering::Relaxed) {
        u32::MAX => sample(),
        c => Some(c),
    }
}

/// Whether the theme is light.
pub fn light() -> bool {
    panel_color().is_some_and(|c| (c & 0xff) * 299 + (c >> 8 & 0xff) * 587 + (c >> 16 & 0xff) * 114 > 128_000)
}

/// Discord's settings changed (USER_SETTINGS_PROTO_UPDATE), or the panel was just found: once Discord has drawn the new theme, read the colour
/// again and redraw if it differs.
pub fn settings_changed() {
    std::thread::spawn(|| {
        for wait in [500, 1500, 3000] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let old = COLOR.load(Ordering::Relaxed);
            if sample().is_some_and(|c| c != old) {
                crate::native::redraw();
            }
        }
    });
}

/// Reads the pixel just below the mic button (inside the panel) into COLOR.
fn sample() -> Option<u32> {
    #[link(name = "user32")]
    extern "system" {
        fn GetDC(h: *mut c_void) -> *mut c_void;
        fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetPixel(dc: *mut c_void, x: i32, y: i32) -> u32;
    }
    let r = crate::gameactivity::mute_rect()?;
    let c = unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let c = GetPixel(dc, r[0] + r[2] / 2, r[1] + r[3] + 4);
        ReleaseDC(std::ptr::null_mut(), dc);
        c
    };
    (c != u32::MAX).then(|| {
        COLOR.store(c, Ordering::Relaxed);
        c
    })
}
