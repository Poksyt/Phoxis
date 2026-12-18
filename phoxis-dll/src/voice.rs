//! DisableCallIdle and VolumeBooster. Both are small code patches found by the installer (see settings_section.py).
use crate::{at, write_mem, F};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Bytes each patched address had before we touched it, so turning a plugin off restores them.
static ORIGINAL: Mutex<BTreeMap<usize, Vec<u8>>> = Mutex::new(BTreeMap::new());

unsafe fn patch(addr: usize, on: bool, bytes: &[u8]) {
    let mut o = ORIGINAL.lock().unwrap_or_else(|e| e.into_inner());
    let orig = o.entry(addr).or_insert_with(|| std::slice::from_raw_parts(addr as *const u8, bytes.len()).to_vec());
    write_mem(addr, if on { bytes } else { orig });
}

/// The call idle manager schedules its "alone in the call" / idle disconnect (180 s) in one function that returns
/// nothing; returning at once means the timer never starts.
pub fn call_idle(on: bool) {
    unsafe { patch(at(F::CallIdle), on, &[0xc3]) }
}

/// Discord's volume sliders run over positions 0..200 with a curve whose upper half is 10^((p/100-1)*K/20), K = 6.0, so
/// position 200 is 200%, and the voice engine clamps volumes at 200%. The installer points those numbers at a block of
/// our own (see `_volume_limits` in settings_section.py): K (f64), the track length (f64, f32), the volume cap (f32).
/// With multiplier m the track runs to 200m and its end is 200m%, so the slider's tooltip (its position) reads the
/// real maximum.
fn limits(m: f64) -> (f64, f64, f32) {
    let m = m.max(1.0);
    let end = 200.0 * m; // track length and top volume, in percent
    (20.0 * (2.0 * m).log10() / (end / 100.0 - 1.0), end, end as f32)
}

/// The media engine (discord_media_core.dll, in Discord's process) turns every user and stream volume into a gain
/// with `clamp(v, 0, 200) / 100`; this is its `movss xmm0, [200.0]; minss xmm0, xmm1`, matched with its surroundings.
const MEDIA_CLAMP: &[Option<u8>] = &{
    const fn b(s: &[u8; 50], mask: u64) -> [Option<u8>; 50] {
        let mut out = [None; 50];
        let mut i = 0;
        while i < 50 {
            if mask & (1 << i) == 0 {
                out[i] = Some(s[i]);
            }
            i += 1;
        }
        out
    }
    // wildcards: the jump offset (12) and the three rip offsets (17..21, 33..37, 45..49)
    b(b"\x66\x0f\x7e\xc0\x01\xc0\x3d\xff\xff\xff\xfe\x76\x09\xf3\x0f\x10\x05\0\0\0\0\xc3\x0f\x57\xc9\xf3\x0f\x5f\xc8\xf3\x0f\x10\x05\0\0\0\0\xf3\x0f\x5d\xc1\xf3\x0f\x5e\x05\0\0\0\0\xc3",
      1 << 12 | 0xf << 17 | 0xf << 33 | 0xf << 45)
};
/// Where the 12 bytes to replace start in MEDIA_CLAMP.
const MEDIA_CLAMP_AT: usize = 29;

/// The engine's 200% gain cap, lifted (`movaps xmm0, xmm1` and nops: gain = max(v, 0) / 100) or put back. The engine is
/// loaded once Discord's voice starts, so this waits for it.
fn media_clamp(on: bool) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(n: *const u16) -> usize;
    }
    std::thread::spawn(move || {
        let name: Vec<u16> = "discord_media_core.dll\0".encode_utf16().collect();
        let base = loop {
            match unsafe { GetModuleHandleW(name.as_ptr()) } {
                0 => std::thread::sleep(std::time::Duration::from_secs(1)),
                b => break b,
            }
        };
        unsafe {
            let size = *((base + *((base + 0x3c) as *const u32) as usize + 0x50) as *const u32) as usize; // SizeOfImage
            let image = std::slice::from_raw_parts(base as *const u8, size);
            let found = image.windows(MEDIA_CLAMP.len())
                .position(|w| w.iter().zip(MEDIA_CLAMP).all(|(b, p)| p.map_or(true, |p| p == *b)))
                .or_else(|| ORIGINAL.lock().ok()?.keys().find(|a| (base..base + size).contains(a)).map(|a| a - base - MEDIA_CLAMP_AT));
            match found {
                Some(at) => patch(base + at + MEDIA_CLAMP_AT, on, &[0x0f, 0x28, 0xc1, 0x0f, 0x1f, 0x80, 0, 0, 0, 0, 0x66, 0x90]),
                None => crate::log("VolumeBooster: the media engine's volume cap not found; volumes stop at 200%"),
            }
        }
    });
}

/// Sets the curve and caps, and lifts the 200 clamp on volumes loaded from synced settings.
pub fn volume(on: bool) {
    // the maximum in percent; older settings kept a multiplier of 200%, moved over once so the slider shows it
    let num = |k: &str| crate::option(&format!("VolumeBooster.{k}")).and_then(|v| v.trim().parse::<f64>().ok());
    if num("max").is_none() {
        if let Some(old) = num("multiplier") {
            crate::set_option("VolumeBooster.max", &format!("{}", (old * 200.0).round()));
        }
    }
    let m = num("max").map(|max| max / 200.0).unwrap_or(2.0);
    let (k, end, cap) = if on { limits(m) } else { (6.0, 200.0, 200.0) };
    let mut block = Vec::with_capacity(24);
    block.extend_from_slice(&k.to_le_bytes());
    block.extend_from_slice(&end.to_le_bytes());
    block.extend_from_slice(&(end as f32).to_le_bytes());
    block.extend_from_slice(&cap.to_le_bytes());
    unsafe {
        write_mem(at(F::VolScale), &block);
        // `movapd xmm1, xmmN` (N = 200.0) before `minsd xmm1, xmm0` -> `movapd xmm1, xmm0`: min(v, v), no upper bound
        patch(at(F::VolClamp), on, &[0x66, 0x0f, 0x28, 0xc8, 0x90]);
    }
    media_clamp(on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_end_is_the_boosted_max() {
        for m in [1.0, 2.0, 2.5, 5.0] {
            let (k, end, _) = limits(m);
            let v = 100.0 * 10f64.powf((end / 100.0 - 1.0) * k / 20.0);
            assert!((v - 200.0 * m).abs() < 1e-6, "{m}");
        }
    }
}
