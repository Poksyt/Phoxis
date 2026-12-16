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
}

/// Copies the matching picker sheets over the ones in Discord's media cache.
fn swap_sheets(on: bool) {
    let exe = std::env::current_exe().unwrap_or_default();
    let Some(install) = exe.parent().and_then(Path::parent) else { return };
    let flavour = install.file_name().unwrap_or_default();
    let backup = crate::home().join("backup").join(flavour).join(if on { "media-apple" } else { "media" });
    let Ok(sheets) = std::fs::read_dir(&backup) else { return };
    let mut cache = vec![];
    walk(&install.join("phoenix").join("media"), &mut cache);
    for sheet in sheets.flatten() {
        if let Some(target) = cache.iter().find(|p| p.file_name() == Some(&sheet.file_name())) {
            let _ = std::fs::copy(sheet.path(), target);
        }
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, out) } else { out.push(p) }
    }
}
