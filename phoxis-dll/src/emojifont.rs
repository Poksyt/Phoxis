//! Emoji in plain text (channel and server names, text fields) for emoji fonts made of pictures. Messages use Discord's
//! own emoji images, but plain text uses the Windows emoji font, and Discord can only draw fonts whose emoji are
//! coloured shapes. With one made of pictures (an Apple emoji font put in Windows' place) it finds "no color layers" and
//! leaves a gap. Three of GPUI's DirectWrite functions are hooked: when an emoji has no layers, `layers` asks Windows for
//! its picture and scales it, and `bounds` and `raster` then answer with that. Other fonts are left as they are.
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

/// GPUI's RenderGlyphParams.
#[repr(C)]
struct Glyph {
    font: usize,
    id: u32,
    size: f32,
    scale: f32,
    _subpixel: [u8; 3],
    emoji: u8,
}

/// Where the glyph goes, from its origin on the baseline (x, y, width, height), and its pixels (BGRA, straight alpha).
struct Picture {
    rect: [i32; 4],
    pixels: Vec<u8>,
}

type Key = (usize, u32, u32);
fn key(g: &Glyph) -> Key {
    (g.font, g.id, (g.size * g.scale).to_bits())
}

fn pictures() -> std::sync::MutexGuard<'static, HashMap<Key, Picture>> {
    static P: OnceLock<Mutex<HashMap<Key, Picture>>> = OnceLock::new();
    P.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

type Layers = extern "C" fn(*mut [usize; 3], *const u8, usize, usize, *const Glyph) -> usize;
type Bounds = extern "C" fn(*mut [i32; 5], usize, *const Glyph) -> usize;
type Raster = extern "C" fn(*mut Image, usize, *const Glyph, *const [i32; 4]) -> usize;
static mut ORIGINAL: [usize; 3] = [0; 3];

/// Result<(Size, Vec<u8>)>; a capacity of usize::MAX would be the error.
#[repr(C)]
struct Image {
    size: [i32; 2],
    cap: usize,
    ptr: *mut u8,
    len: usize,
}

/// `layers(out: &mut Vec, fonts: *Font, fonts len, .., glyph)`: called for every emoji, with the fonts locked.
extern "C" fn layers(out: *mut [usize; 3], fonts: *const u8, n: usize, x: usize, glyph: *const Glyph) -> usize {
    unsafe {
        let original: Layers = std::mem::transmute(ORIGINAL[0]);
        let r = original(out, fonts, n, x, glyph);
        let g = &*glyph;
        if (*out)[0] != usize::MAX && (*out)[2] == 0 && g.font < n && !pictures().contains_key(&key(g)) {
            let face = *(fonts.add(64 * g.font + 0x18) as *const *mut c_void); // IDWriteFontFace3
            if let Some(p) = picture(face, g.id as u16, g.size * g.scale) {
                pictures().insert(key(g), p);
            }
        }
        r
    }
}

extern "C" fn bounds(out: *mut [i32; 5], this: usize, glyph: *const Glyph) -> usize {
    unsafe {
        let original: Bounds = std::mem::transmute(ORIGINAL[1]);
        let r = original(out, this, glyph);
        if (*glyph).emoji == 1 && (*out)[0] == 0 {
            if let Some(p) = pictures().get(&key(&*glyph)) {
                (&mut (*out))[1..].copy_from_slice(&p.rect);
            }
        }
        r
    }
}

extern "C" fn raster(out: *mut Image, this: usize, glyph: *const Glyph, rect: *const [i32; 4]) -> usize {
    unsafe {
        if (*glyph).emoji == 1 {
            if let Some(p) = pictures().get(&key(&*glyph)).filter(|p| p.rect[2..] == (&(*rect))[2..]) {
                let alloc: extern "C" fn(usize, usize) -> *mut u8 = std::mem::transmute(crate::alloc_fn());
                let len = p.pixels.len();
                let ptr = alloc(len, 1); // Discord frees it
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(p.pixels.as_ptr(), ptr, len);
                    out.write(Image { size: [p.rect[2], p.rect[3]], cap: len, ptr, len });
                    return out as usize;
                }
            }
        }
        let original: Raster = std::mem::transmute(ORIGINAL[2]);
        original(out, this, glyph, rect)
    }
}

pub fn install(functions: [usize; 3]) {
    // push rbp, r15, r14, r13, r12, rsi, rdi, rbx; sub rsp, imm32; lea rbp, [rsp+imm32]
    const START: [u8; 15] = [0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec];
    unsafe {
        if !functions.iter().all(|f| {
            let p = std::slice::from_raw_parts(*f as *const u8, 27);
            p[..15] == START && p[19..23] == [0x48, 0x8d, 0xac, 0x24]
        }) {
            return crate::log("emojifont: glyph functions not recognised; emoji in names stay as Discord draws them");
        }
        let hooks = [layers as Layers as usize, bounds as Bounds as usize, raster as Raster as usize];
        for (n, (f, hook)) in functions.into_iter().zip(hooks).enumerate() {
            match crate::frames::hook_prologue(f, hook, 27) {
                Some(t) => ORIGINAL[n] = t,
                None => return,
            }
        }
    }
}

// ---- the picture, from DirectWrite and scaled by GDI+ ----

#[repr(C)]
#[derive(Default)]
struct ImageData {
    data: usize,
    size: u32,
    _id: u32,
    per_em: u32,
    pixels: [u32; 2],
    origin: [i32; 2], // the glyph's origin on the baseline, from the picture's top left
    _others: [i32; 6],
}

#[link(name = "shlwapi")]
extern "system" {
    fn SHCreateMemStream(data: *const u8, len: u32) -> *mut c_void;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const [usize; 3], output: *mut c_void) -> i32;
    fn GdipCreateBitmapFromStream(s: *mut c_void, b: *mut *mut c_void) -> i32;
    fn GdipCreateBitmapFromScan0(w: i32, h: i32, stride: i32, format: i32, scan0: *mut u8, b: *mut *mut c_void) -> i32;
    fn GdipGetImageGraphicsContext(b: *mut c_void, g: *mut *mut c_void) -> i32;
    fn GdipSetInterpolationMode(g: *mut c_void, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(g: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRectI(g: *mut c_void, img: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32;
    fn GdipDeleteGraphics(g: *mut c_void) -> i32;
    fn GdipDisposeImage(img: *mut c_void) -> i32;
}

/// The function at `index` of a COM object's table.
unsafe fn method(object: *mut c_void, index: usize) -> usize {
    *(*(object as *const *const usize)).add(index)
}

unsafe fn release(object: *mut c_void) {
    let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(object, 2));
    f(object);
}

/// Glyph `id` at `px` pixels per em, when the font has a picture (PNG) for it.
unsafe fn picture(face: *mut c_void, id: u16, px: f32) -> Option<Picture> {
    const FONT_FACE_4: [u8; 16] = [0x04, 0xa9, 0xf2, 0x27, 0xb8, 0x4e, 0x1d, 0x44, 0x96, 0x78, 0x05, 0x63, 0xf5, 0x3e, 0x3e, 0x2f];
    const PNG: u32 = 0x10;
    let query: extern "system" fn(*mut c_void, *const [u8; 16], *mut *mut c_void) -> i32 = std::mem::transmute(method(face, 0));
    let mut face4 = std::ptr::null_mut();
    if query(face, &FONT_FACE_4, &mut face4) < 0 || face4.is_null() {
        return None;
    }
    let get: extern "system" fn(*mut c_void, u16, u32, u32, *mut ImageData, *mut *mut c_void) -> i32 = std::mem::transmute(method(face4, 51));
    let done: extern "system" fn(*mut c_void, *mut c_void) = std::mem::transmute(method(face4, 52));
    let (mut image, mut context) = (ImageData::default(), std::ptr::null_mut());
    let mut picture = None;
    if get(face4, id, px.ceil() as u32, PNG, &mut image, &mut context) >= 0 && image.data != 0 {
        if let Some(rect) = place(&image, px) {
            picture = scaled(image.data as *const u8, image.size, rect).map(|pixels| Picture { rect, pixels });
        }
        done(face4, context);
    }
    release(face4);
    picture
}

/// Where the picture goes at `px` pixels per em; None when there is nothing to draw.
fn place(image: &ImageData, px: f32) -> Option<[i32; 4]> {
    let scale = px / image.per_em as f32;
    let at = |v: i32| (-v as f32 * scale).round() as i32;
    let long = |v: u32| (v as f32 * scale).round() as i32;
    let (w, h) = (long(image.pixels[0]), long(image.pixels[1]));
    (scale.is_finite() && (1..=2048).contains(&w) && (1..=2048).contains(&h)).then(|| [at(image.origin[0]), at(image.origin[1]), w, h])
}

unsafe fn scaled(png: *const u8, len: u32, [_, _, w, h]: [i32; 4]) -> Option<Vec<u8>> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let mut token = 0;
        GdiplusStartup(&mut token, &[1, 0, 0], std::ptr::null_mut());
    });
    let stream = SHCreateMemStream(png, len);
    if stream.is_null() {
        return None;
    }
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let (mut from, mut to, mut g) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    let mut ok = GdipCreateBitmapFromStream(stream, &mut from) == 0;
    ok = ok && GdipCreateBitmapFromScan0(w, h, w * 4, 0x26200a, pixels.as_mut_ptr(), &mut to) == 0; // 32bpp ARGB
    ok = ok && GdipGetImageGraphicsContext(to, &mut g) == 0;
    if ok {
        GdipSetInterpolationMode(g, 7); // high quality bicubic
        GdipSetPixelOffsetMode(g, 2); // high quality
        ok = GdipDrawImageRectI(g, from, 0, 0, w, h) == 0;
        GdipDeleteGraphics(g);
    }
    for b in [to, from] {
        if !b.is_null() {
            GdipDisposeImage(b);
        }
    }
    release(stream);
    ok.then_some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_scales() {
        let i = ImageData { data: 1, per_em: 160, pixels: [160, 160], origin: [0, 128], ..Default::default() };
        assert_eq!(place(&i, 20.0), Some([0, -16, 20, 20]));
        assert_eq!(place(&i, 0.0), None);
        assert_eq!(place(&ImageData { data: 1, per_em: 0, ..Default::default() }, 20.0), None);
        // a red 1x1 PNG, drawn at 4x4: BGRA
        const RED: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde\0\0\0\x0cIDATx\x9cc\xf8\xcf\xc0\0\0\x03\x01\x01\0\xc9\xfe\x92\xef\0\0\0\0IEND\xaeB`\x82";
        let p = unsafe { scaled(RED.as_ptr(), RED.len() as u32, [0, 0, 4, 4]) }.unwrap();
        assert_eq!(p.len(), 64);
        let [b, g, r, _] = p[4 * 5..4 * 6] else { unreachable!() };
        assert!(b < 5 && g < 5 && r > 250, "{b} {g} {r}");
    }
}
