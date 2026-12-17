//! EmojiReplace on/off. The installer patches Discord's emoji tables to Apple images (phoxis/plugins/emoji_replace.py)
//! and keeps both table sets at the end of the `.phxemo` section, plus both sets of picker sprite sheets in
//! %APPDATA%\Phoxis\backup\<install>\media (Twemoji) and media-apple. Switching writes one set back. Discord keeps
//! decoded emoji in memory, so a change shows after Discord restarts.
use std::path::{Path, PathBuf};

/// (entries rva, entries len, chunks rva, chunks len, original bytes, Apple bytes)
fn tables() -> Option<(usize, usize, usize, usize, &'static [u8], &'static [u8])> {
    let (sec, size) = crate::section(b".phxemo\0")?;
    unsafe {
        let trailer = std::slice::from_raw_parts((sec + size - 16) as *const u8, 16);
        if &trailer[..8] != b"PHXEMO01" {
            return None;
        }
        let blob = sec + u64::from_le_bytes(trailer[8..].try_into().ok()?) as usize;
        let h = std::slice::from_raw_parts(blob as *const u32, 4);
        let (e, el, c, cl) = (h[0] as usize, h[1] as usize, h[2] as usize, h[3] as usize);
        let orig = std::slice::from_raw_parts((blob + 16) as *const u8, el + cl);
        let apple = std::slice::from_raw_parts((blob + 16 + el + cl) as *const u8, el + cl);
        Some((e, el, c, cl, orig, apple))
    }
}

pub fn apply(on: bool) {
    if let Some((e, el, c, cl, orig, apple)) = tables() {
        let src = if on { apple } else { orig };
        let base = crate::image_base();
        unsafe {
            crate::write_mem(base + e, &src[..el]);
            crate::write_mem(base + c, &src[el..el + cl]);
        }
    }
    std::thread::spawn(move || swap_sheets(on));
    // Discord downloads a picker sheet when its category is first shown: keep turning new ones Apple
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(15));
            if crate::enabled("EmojiReplace") {
                swap_sheets(true);
            }
        });
    });
}

/// Puts the Apple (or Twemoji) picker sheets into Discord's media cache. The installer keeps both as
/// %APPDATA%\Phoxis\backup\<install>\media(-apple)\<sha256(url)>.png; a cache file is named sha256(url)-..., and is
/// Discord's LDHTTP1 header followed by the PNG, so only the PNG after the header is swapped.
fn swap_sheets(on: bool) {
    let exe = std::env::current_exe().unwrap_or_default();
    let Some(install) = exe.parent().and_then(Path::parent) else { return };
    let flavour = install.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let backup = crate::home().join("backup").join(&flavour).join(if on { "media-apple" } else { "media" });
    let Ok(sheets) = std::fs::read_dir(&backup) else { return };
    let sheets: Vec<(String, PathBuf)> = sheets.flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().strip_suffix(".png")?.to_string(), e.path())))
        .collect();
    let mut cache = vec![];
    let data = std::env::var_os("LOCALAPPDATA").map(|l| Path::new(&l).join(format!("{flavour}-PhoenixData")).join("media"));
    if let Some(d) = data {
        walk(&d, &mut cache);
    }
    walk(&install.join("phoenix").join("media"), &mut cache);
    for path in cache {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some((_, png)) = sheets.iter().find(|(h, _)| name.len() >= 64 && name[..64] == **h) else { continue };
        let (Ok(raw), Ok(png)) = (std::fs::read(&path), std::fs::read(png)) else { continue };
        let Some(at) = raw.windows(8).position(|w| w == b"\x89PNG\r\n\x1a\n") else { continue };
        if raw[at..] != png[..] {
            let mut out = raw[..at].to_vec();
            out.extend_from_slice(&png);
            let _ = std::fs::write(&path, out);
        }
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, out) } else { out.push(p) }
    }
}
