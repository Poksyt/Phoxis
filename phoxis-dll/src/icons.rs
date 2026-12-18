//! MediaPlayer's icons inside Discord. Discord draws icons by name from its built-in icon bundle; the installer
//! replaces the pictures of a few icons Discord hardly ever shows (the "...Retry" error icons) with Phoxis's own
//! (phoxis/icons/*.svg, see ICON_CARRIERS in settings_section.py), so a Discord button given one of these names shows
//! Phoxis's icon, drawn and tinted by Discord like its own.
//!
//! The installer also makes Discord's asset lookup (emoji, images) ask `asset` first.

pub const SHUFFLE_ICON: &str = "HammerRetry";
pub const PREVIOUS_ICON: &str = "PuzzlePieceRetry";
pub const PLAY_ICON: &str = "PaintbrushThickRetry";
pub const PAUSE_ICON: &str = "PaintbrushThinRetry";
pub const NEXT_ICON: &str = "StickerRetry";
pub const REPEAT_ICON: &str = "WidgetsRetry";
pub const REPEAT_ONE_ICON: &str = "StageRetry";
pub const OPEN_ICON: &str = "FlagRetry";

/// The speaker for a volume of 0..100: muted at 0, then one to three waves.
pub fn volume_icon(v: i32) -> &'static str {
    match v {
        i32::MIN..=0 => "CalendarRetry",
        1..=33 => "GroupRetry",
        34..=66 => "ThreadRetry",
        _ => "UserRetry",
    }
}

/// The album cover being shown: (its asset path, its bytes).
static COVER: std::sync::Mutex<Option<(&'static str, &'static [u8])>> = std::sync::Mutex::new(None);

/// The asset path to show the cover in `file` with (its contents are served by `asset`), or None without one.
/// `key` names the track: a new path per track, as Discord keeps loaded images by path.
pub fn cover_path(file: &str, key: &str) -> Option<&'static str> {
    if file.is_empty() {
        return None;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in key.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let path = crate::native::intern(&format!("phoxis/cover/{h:016x}"));
    let mut c = COVER.lock().unwrap_or_else(|e| e.into_inner());
    if c.map(|c| c.0) != Some(path) {
        let bytes = std::fs::read(file).ok()?;
        // shortcut: each track's cover stays in memory (Discord may still hold the old slice); a few hundred KB per
        // track, fine for a session; free old ones if long sessions ever matter
        *c = Some((path, Box::leak(bytes.into_boxed_slice())));
    }
    Some(path)
}

/// Files Phoxis serves through Discord's asset lookup: the album cover.
fn lookup(path: &[u8]) -> Option<&'static [u8]> {
    let c = (*COVER.lock().unwrap_or_else(|e| e.into_inner()))?;
    (path == c.0.as_bytes()).then_some(c.1)
}

/// Called by the installer's stub at the start of Discord's asset lookup, whose result is the file's bytes as
/// {tag, ptr, len}: tag u64::MAX = borrowed (static) bytes, u64::MAX - 1 = no such file, else an owned Vec's capacity.
/// Fills `out` with Phoxis's borrowed bytes and returns true; false lets Discord look the path up itself.
extern "C" fn asset(out: *mut u64, path: *const u8, len: usize) -> bool {
    let p = unsafe { std::slice::from_raw_parts(path, len) };
    let Some(data) = lookup(p) else { return false };
    unsafe { std::slice::from_raw_parts_mut(out, 3).copy_from_slice(&[u64::MAX, data.as_ptr() as u64, data.len() as u64]) };
    true
}

/// Writes `asset` into the installer's slot.
pub fn install() {
    unsafe {
        let slot = crate::at(crate::F::AssetSlot);
        if slot != crate::image_base() {
            crate::write_mem(slot, &(asset as extern "C" fn(*mut u64, *const u8, usize) -> bool as usize).to_le_bytes());
        }
    }
}

