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
/// GameActivityToggle's controller, and it being crossed out step by step; the last one is the finished slash.
pub const GAME_ON: &str = "ChannelListRetry";
pub const GAME_OFF: [&str; 4] = ["ChatRetry", "SlashRetry", "ExperimentalGameControllerLink", "ExperimentalGameControllerTransfer"];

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

/// The asset path of a tooltip's arrow in these colours (Hsla): a 14px square with the arrow in its top 6px.
pub fn arrow_path(bg: [f32; 4], border: [f32; 4]) -> &'static str {
    let css = |[h, s, l, a]: [f32; 4]| format!("hsla({:.1},{:.1}%,{:.1}%,{a:.3})", h * 360.0, s * 100.0, l * 100.0);
    crate::native::intern(&format!("{ARROW}{}/{}", css(bg), css(border)))
}
const ARROW: &str = "phoxis/arrow/";

fn arrow(colors: &str) -> Option<&'static [u8]> {
    let (bg, border) = colors.split_once('/')?;
    let line = "M0 0.5 1 0.5 5.7 5.7a1.8 1.8 0 0 0 2.6 0L13 0.5 14 0.5";
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" width="14" height="14"><path fill="{bg}" d="M0.5 0 1 0.5 5.7 5.7a1.8 1.8 0 0 0 2.6 0L13 0.5 13.5 0z"/><path fill="none" stroke="{border}" d="{line}"/><path fill="{bg}" d="M1.7 0h10.6v1h-10.6z"/></svg>"#);
    Some(crate::native::intern(&svg).as_bytes())
}

/// Files Phoxis serves through Discord's asset lookup: the album cover, tooltip arrows.
fn lookup(path: &[u8]) -> Option<&'static [u8]> {
    if let Some(colors) = std::str::from_utf8(path).ok().and_then(|p| p.strip_prefix(ARROW)) {
        return arrow(colors);
    }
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

