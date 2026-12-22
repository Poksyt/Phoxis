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

/// Discord's colours for a tooltip as Hsla: background, border, text. Read from its current theme (Discord's own
/// function gives it; needs the app of the user panel's view, so only while page 201 is drawn), else close ones.
pub fn tooltip_colors() -> [[f32; 4]; 3] {
    use crate::{off, F};
    if off(F::ThemeOf) == 0 || off(F::SessionOf) == 0 {
        return if light() { [[0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 0.85, 1.0], [0.0, 0.0, 0.1, 1.0]] } else { [[0.65, 0.08, 0.05, 1.0], [0.65, 0.05, 0.16, 1.0], [0.65, 0.04, 0.9, 1.0]] };
    }
    unsafe {
        let app = (*std::ptr::addr_of!(crate::CALLER_REGS))[off(F::HostApp)];
        let theme_of: extern "C" fn(usize) -> usize = std::mem::transmute(crate::at(F::ThemeOf));
        let theme = theme_of(app);
        // the colours are behind a reference of one of three kinds, whose data starts at another place each
        let colors = *((theme + 0x18) as *const usize) + match *((theme + 0x10) as *const usize) { 0 => 0, 1 => 0x70, _ => 0x10 };
        let border = if *((theme + 0xaf) as *const u8) != 0 { 0x50 } else { 0x1b4 };
        let [bg, border, text] = [0xc0, border, 0xab4].map(|o| *((colors + o) as *const u32));
        [hsla(bg), hsla(over(border, bg)), hsla(text)]
    }
}

/// A colour (0xRRGGBBAA) painted over an opaque one: Discord's borders are see-through.
fn over(top: u32, bottom: u32) -> u32 {
    let a = top & 0xff;
    [24, 16, 8].iter().fold(0xff, |c, k| c | ((top >> k & 0xff) * a + (bottom >> k & 0xff) * (255 - a)) / 255 << k)
}

#[cfg(test)]
#[test]
fn paints_over() {
    assert_eq!([over(0xffffffff, 0x102030ff), over(0xffffff00, 0x102030ff)], [0xffffffff, 0x102030ff]);
    assert_eq!(over(0x5d63701f, 0x161b24ff), 0x1e232dff);
}

/// 0xRRGGBBAA as GPUI's Hsla.
fn hsla(c: u32) -> [f32; 4] {
    let mut h = crate::popup::player::hsla(c >> 24 | c >> 8 & 0xff00 | (c & 0xff00) << 8);
    h[3] = (c & 0xff) as f32 / 255.0;
    h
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
