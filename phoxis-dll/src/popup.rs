//! Plugin settings modal, drawn like Vencord's: the plugin's name with a close button, its description, then a
//! "Settings" section with each option's title, description and control (switch, slider, text field or dropdown).
//! Every change is saved right away and re-applies the plugin. A borderless window owned by Discord's, on its own
//! thread; colours come from Discord's current theme, read off the screen when the modal opens.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Kind;

#[path = "player.rs"]
pub(crate) mod player;

type Hwnd = *mut c_void;
type Hdc = *mut c_void;

#[repr(C)]
struct WndClass {
    style: u32,
    proc_: extern "system" fn(Hwnd, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: *mut c_void,
    icon: *mut c_void,
    cursor: *mut c_void,
    background: *mut c_void,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}

#[repr(C)]
struct PaintStruct {
    dc: Hdc,
    erase: i32,
    rc: [i32; 4],
    restore: i32,
    inc: i32,
    reserved: [u8; 32],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(c: *const WndClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32,
                       parent: Hwnd, menu: *mut c_void, inst: *mut c_void, param: *mut c_void) -> Hwnd;
    fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(m: *mut Msg, h: Hwnd, a: u32, b: u32) -> i32;
    fn IsDialogMessageW(h: Hwnd, m: *mut Msg) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(h: Hwnd) -> i32;
    fn SendMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn GetWindowTextW(h: Hwnd, buf: *mut u16, n: i32) -> i32;
    fn GetDlgItem(h: Hwnd, id: i32) -> Hwnd;
    fn GetDlgCtrlID(h: Hwnd) -> i32;
    fn GetParent(h: Hwnd) -> Hwnd;
    fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
    fn GetDpiForWindow(h: Hwnd) -> u32;
    fn SetForegroundWindow(h: Hwnd) -> i32;
    fn GetDC(h: Hwnd) -> Hdc;
    fn ReleaseDC(h: Hwnd, dc: Hdc) -> i32;
    fn BeginPaint(h: Hwnd, ps: *mut PaintStruct) -> Hdc;
    fn EndPaint(h: Hwnd, ps: *const PaintStruct) -> i32;
    fn GetClientRect(h: Hwnd, r: *mut [i32; 4]) -> i32;
    fn GetWindowRect(h: Hwnd, r: *mut [i32; 4]) -> i32;
    fn FillRect(dc: Hdc, r: *const [i32; 4], b: *mut c_void) -> i32;
    fn DrawTextW(dc: Hdc, s: *const u16, n: i32, r: *mut [i32; 4], f: u32) -> i32;
    fn InvalidateRect(h: Hwnd, r: *const [i32; 4], erase: i32) -> i32;
    fn SetWindowLongPtrW(h: Hwnd, i: i32, v: isize) -> isize;
    fn GetWindowLongPtrW(h: Hwnd, i: i32) -> isize;
    fn SetCapture(h: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn SetFocus(h: Hwnd) -> Hwnd;
    fn ScrollWindowEx(h: Hwnd, dx: i32, dy: i32, s: *const c_void, c: *const c_void, rgn: *mut c_void, u: *mut c_void, f: u32) -> i32;
    fn ShowWindow(h: Hwnd, cmd: i32) -> i32;
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn MonitorFromWindow(h: Hwnd, f: u32) -> *mut c_void;
    fn GetMonitorInfoW(m: *mut c_void, i: *mut [u32; 10]) -> i32;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h2: i32, f: u32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(c: u32) -> *mut c_void;
    fn SetTextColor(dc: Hdc, c: u32) -> u32;
    fn SetBkColor(dc: Hdc, c: u32) -> u32;
    fn SetBkMode(dc: Hdc, m: i32) -> i32;
    fn SelectObject(dc: Hdc, o: *mut c_void) -> *mut c_void;
    fn DeleteObject(o: *mut c_void) -> i32;
    fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, i: u32, u: u32, s: u32, cs: u32, op: u32, cp: u32,
                   q: u32, pf: u32, face: *const u16) -> *mut c_void;
    fn GetPixel(dc: Hdc, x: i32, y: i32) -> u32;
    fn GetTextExtentPoint32W(dc: Hdc, s: *const u16, n: i32, size: *mut [i32; 2]) -> i32;
    fn CreateCompatibleDC(dc: Hdc) -> Hdc;
    fn CreateCompatibleBitmap(dc: Hdc, w: i32, h: i32) -> *mut c_void;
    fn BitBlt(d: Hdc, x: i32, y: i32, w: i32, h: i32, s: Hdc, sx: i32, sy: i32, op: u32) -> i32;
    fn DeleteDC(dc: Hdc) -> i32;
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: Hwnd, attr: u32, v: *const c_void, n: u32) -> i32;
}
#[link(name = "uxtheme")]
extern "system" {
    fn SetWindowTheme(h: Hwnd, app: *const u16, idlist: *const u16) -> i32;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const [usize; 3], output: *mut c_void) -> i32;
    fn GdipCreateFromHDC(dc: Hdc, g: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(g: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(g: *mut c_void, m: i32) -> i32;
    fn GdipCreateSolidFill(argb: u32, b: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(b: *mut c_void) -> i32;
    fn GdipFillEllipse(g: *mut c_void, b: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipCreatePen1(argb: u32, w: f32, unit: i32, p: *mut *mut c_void) -> i32;
    fn GdipDeletePen(p: *mut c_void) -> i32;
    fn GdipDrawLine(g: *mut c_void, p: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipCreatePath(mode: i32, p: *mut *mut c_void) -> i32;
    fn GdipDeletePath(p: *mut c_void) -> i32;
    fn GdipAddPathArc(p: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipClosePathFigure(p: *mut c_void) -> i32;
    fn GdipFillPath(g: *mut c_void, b: *mut c_void, p: *mut c_void) -> i32;
    fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, p: *mut c_void) -> i32;
}

// ---- colours (0x00BBGGRR), from Discord's theme when the modal opens; see `theme_from` ----

static mut BG: u32 = 0x00_12_10_10;
static mut FIELD: u32 = 0x00_1e_1b_1b;
static mut LINE: u32 = 0x00_2e_2a_2a;
static mut TEXT: u32 = 0x00_f3_ee_ec;
static mut MUTED: u32 = 0x00_9f_96_94;
static mut OFF: u32 = 0x00_7a_74_72; // switch track when off
static mut DARK: bool = true;
const BLURPLE: u32 = 0x00_f2_65_58;

/// Discord draws itself on the GPU with its own themes (dark, light, midnight, gradients), so the modal copies the
/// page background from the screen next to the button that opened it and derives the rest from it.
unsafe fn theme_from(x: i32, y: i32) {
    let dc = GetDC(std::ptr::null_mut());
    let c = GetPixel(dc, x, y);
    ReleaseDC(std::ptr::null_mut(), dc);
    if c == 0xffff_ffff {
        return; // off screen: keep the defaults
    }
    let (r, g, b) = ((c & 0xff) as i32, (c >> 8 & 0xff) as i32, (c >> 16 & 0xff) as i32);
    let light = r * 299 + g * 587 + b * 114 > 128_000;
    let shift = |d: i32| (r + d).clamp(0, 255) as u32 | ((g + d).clamp(0, 255) as u32) << 8 | ((b + d).clamp(0, 255) as u32) << 16;
    DARK = !light;
    BG = c & 0xff_ffff;
    FIELD = shift(if light { -10 } else { 10 });
    LINE = shift(if light { -28 } else { 28 });
    TEXT = if light { 0x00_07_06_06 } else { 0x00_f5_f3_f2 };
    MUTED = if light { 0x00_6d_66_5c } else { 0x00_a7_9f_9c };
    OFF = if light { 0x00_b8_b2_ad } else { 0x00_7a_74_72 };
}

fn argb(c: u32) -> u32 {
    0xff00_0000 | (c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff)
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---- GDI+ shapes (anti-aliased) ----

struct Gfx(*mut c_void);

impl Gfx {
    unsafe fn new(dc: Hdc) -> Gfx {
        static START: std::sync::Once = std::sync::Once::new();
        START.call_once(|| {
            let mut token = 0usize;
            GdiplusStartup(&mut token, &[1, 0, 0], std::ptr::null_mut());
        });
        let mut g = std::ptr::null_mut();
        GdipCreateFromHDC(dc, &mut g);
        GdipSetSmoothingMode(g, 4); // anti-alias
        Gfx(g)
    }
    unsafe fn fill<F: FnOnce(*mut c_void)>(&self, c: u32, f: F) {
        let mut b = std::ptr::null_mut();
        GdipCreateSolidFill(argb(c), &mut b);
        f(b);
        GdipDeleteBrush(b);
    }
    unsafe fn circle(&self, c: u32, x: f32, y: f32, d: f32) {
        self.fill(c, |b| { GdipFillEllipse(self.0, b, x, y, d, d); });
    }
    unsafe fn round_rect(&self, fill: u32, border: Option<u32>, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let mut p = std::ptr::null_mut();
        GdipCreatePath(0, &mut p);
        let d = (2.0 * r).min(w).min(h).max(0.1);
        GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(p);
        self.fill(fill, |b| { GdipFillPath(self.0, b, p); });
        if let Some(bc) = border {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(argb(bc), 1.0, 2, &mut pen);
            GdipDrawPath(self.0, pen, p);
            GdipDeletePen(pen);
        }
        GdipDeletePath(p);
    }
    unsafe fn line(&self, c: u32, width: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        let mut pen = std::ptr::null_mut();
        GdipCreatePen1(argb(c), width, 2, &mut pen);
        GdipDrawLine(self.0, pen, x1, y1, x2, y2);
        GdipDeletePen(pen);
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.0) };
    }
}

/// Paints with `f` into an off-screen bitmap, then copies it to the window (no flicker).
unsafe fn buffered(h: Hwnd, f: impl FnOnce(Hdc, [i32; 4])) {
    let mut ps: PaintStruct = std::mem::zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut r = [0i32; 4];
    GetClientRect(h, &mut r);
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, r[2], r[3]);
    let old = SelectObject(mem, bmp);
    let bg = CreateSolidBrush(BG);
    FillRect(mem, &r, bg);
    DeleteObject(bg);
    f(mem, r);
    BitBlt(dc, 0, 0, r[2], r[3], mem, 0, 0, 0x00CC_0020);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(h, &ps);
}

// ---- state of the open modal (one at a time, on the modal's thread) ----

static OPEN: AtomicBool = AtomicBool::new(false);

struct Modal {
    plugin: usize,
    scale: i32,
    fonts: [*mut c_void; 4], // title, bold, body, small
    texts: Vec<([i32; 4], String, usize, u32)>, // rect (content coordinates), text, font, colour
    fields: Vec<[i32; 4]>,                       // rounded boxes behind text fields
    lines: Vec<i32>,                             // y of separators
    scroll: i32,
    content: i32,
}

static mut M: Option<Modal> = None;

fn modal() -> &'static mut Modal {
    unsafe { (*std::ptr::addr_of_mut!(M)).as_mut().unwrap() }
}

const CLOSE: i32 = 2; // IDCANCEL, so Escape closes too
const FIRST: i32 = 100;

// ---- the switch control (Discord's: a pill with a knob, a check when on and a cross when off) ----

extern "system" fn switch_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let on = GetWindowLongPtrW(h, -21) != 0;
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    let (wd, ht) = (r[2] as f32, r[3] as f32);
                    g.round_rect(if on { BLURPLE } else { OFF }, None, 0.5, 0.5, wd - 1.0, ht - 1.0, (ht - 1.0) / 2.0);
                    let d = ht - 6.0;
                    let x = if on { wd - 3.0 - d } else { 3.0 };
                    g.circle(0x00ff_ffff, x, 3.0, d);
                    let (cx, cy, s) = (x + d / 2.0, 3.0 + d / 2.0, d / 5.0);
                    let c = if on { BLURPLE } else { OFF };
                    if on {
                        g.line(c, 2.0, cx - s, cy, cx - s / 3.0, cy + s * 0.8);
                        g.line(c, 2.0, cx - s / 3.0, cy + s * 0.8, cx + s, cy - s * 0.7);
                    } else {
                        g.line(c, 2.0, cx - s, cy - s, cx + s, cy + s);
                        g.line(c, 2.0, cx - s, cy + s, cx + s, cy - s);
                    }
                });
                0
            }
            0x0201 => {
                // WM_LBUTTONDOWN
                SetWindowLongPtrW(h, -21, (GetWindowLongPtrW(h, -21) == 0) as isize);
                InvalidateRect(h, std::ptr::null(), 0);
                SendMessageW(GetParent(h), 0x0111, GetDlgCtrlID(h) as usize, h as isize);
                0
            }
            0x0102 if wp == 0x20 => switch_proc(h, 0x0201, 0, 0), // space
            0x0087 => 0x0080,                                     // WM_GETDLGCODE: DLGC_WANTCHARS
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

// ---- the slider control (Discord's: marker labels and ticks above a track with a white knob) ----

struct Slider {
    min: f32,
    max: f32,
    step: f32,
    value: f32,
}

fn fmt_num(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 { format!("{}", v.round() as i64) } else { format!("{}", (v * 100.0).round() / 100.0) }
}

unsafe fn slider(h: Hwnd) -> &'static mut Slider {
    &mut *(GetWindowLongPtrW(h, -21) as *mut Slider)
}

unsafe fn slider_set(h: Hwnd, x: i32) {
    let mut r = [0i32; 4];
    GetClientRect(h, &mut r);
    let s = slider(h);
    let pad = 8;
    let t = ((x - pad) as f32 / (r[2] - 2 * pad).max(1) as f32).clamp(0.0, 1.0);
    let v = s.min + t * (s.max - s.min);
    let v = (s.min + ((v - s.min) / s.step).round() * s.step).clamp(s.min, s.max); // sticks to the markers
    if v != s.value {
        s.value = v;
        InvalidateRect(h, std::ptr::null(), 0);
        SendMessageW(GetParent(h), 0x0111, GetDlgCtrlID(h) as usize, h as isize);
    }
}

extern "system" fn slider_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let s = slider(h);
                let small = modal().fonts[3];
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    let pad = 8.0;
                    let span = r[2] as f32 - 2.0 * pad;
                    let at = |v: f32| pad + (v - s.min) / (s.max - s.min) * span;
                    let ty = r[3] as f32 - 10.0;
                    // markers: a label and a tick per step, thinned out to about a dozen
                    let n = ((s.max - s.min) / s.step).round() as i32;
                    let every = (n / 12).max(1);
                    SelectObject(dc, small);
                    SetBkMode(dc, 1);
                    SetTextColor(dc, MUTED);
                    for k in (0..=n).filter(|k| k % every == 0 || *k == n) {
                        let x = at(s.min + k as f32 * s.step);
                        g.line(LINE, 2.0, x, ty - 9.0, x, ty + 7.0);
                        let label = w(&fmt_num(s.min + k as f32 * s.step));
                        let mut lr = [x as i32 - 30, 0, x as i32 + 30, (ty - 10.0) as i32];
                        DrawTextW(dc, label.as_ptr(), -1, &mut lr, 0x1 | 0x8 | 0x20 | 0x100); // centre, bottom, single line
                    }
                    g.round_rect(LINE, None, pad, ty - 2.0, span, 4.0, 2.0);
                    g.round_rect(BLURPLE, None, pad, ty - 2.0, at(s.value) - pad, 4.0, 2.0);
                    g.circle(0x00ff_ffff, at(s.value) - 8.0, ty - 8.0, 16.0);
                });
                0
            }
            0x0201 => {
                SetCapture(h);
                SetFocus(h);
                slider_set(h, (lp & 0xffff) as i16 as i32);
                0
            }
            0x0200 if wp & 1 != 0 => {
                slider_set(h, (lp & 0xffff) as i16 as i32);
                0
            }
            0x0202 => {
                ReleaseCapture();
                0
            }
            0x0100 if wp == 0x25 || wp == 0x27 => {
                // left / right arrow: one step
                let s = slider(h);
                s.value = (s.value + if wp == 0x27 { s.step } else { -s.step }).clamp(s.min, s.max);
                InvalidateRect(h, std::ptr::null(), 0);
                SendMessageW(GetParent(h), 0x0111, GetDlgCtrlID(h) as usize, h as isize);
                0
            }
            0x0087 => 0x0001, // DLGC_WANTARROWS
            0x0082 => {
                // WM_NCDESTROY
                drop(Box::from_raw(GetWindowLongPtrW(h, -21) as *mut Slider));
                DefWindowProcW(h, m, wp, lp)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

// ---- a filled button (Discord's primary blurple), its text the window text ----

extern "system" fn button_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let mut text = [0u16; 128];
                let n = GetWindowTextW(h, text.as_mut_ptr(), 128);
                let bold = modal().fonts[1];
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    g.round_rect(BLURPLE, None, 0.5, 0.5, r[2] as f32 - 1.0, r[3] as f32 - 1.0, 8.0);
                    drop(g);
                    SelectObject(dc, bold);
                    SetBkMode(dc, 1);
                    SetTextColor(dc, 0x00ff_ffff);
                    let mut rr = r;
                    DrawTextW(dc, text.as_ptr(), n, &mut rr, 0x1 | 0x4 | 0x20); // centred, single line
                });
                0
            }
            0x0201 => {
                SendMessageW(GetParent(h), 0x0111, GetDlgCtrlID(h) as usize, h as isize);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

// ---- the close button: a cross ----

extern "system" fn close_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    let (c, s) = (r[2] as f32 / 2.0, r[2] as f32 / 4.0);
                    g.line(MUTED, 2.0, c - s, c - s, c + s, c + s);
                    g.line(MUTED, 2.0, c - s, c + s, c + s, c - s);
                });
                0
            }
            0x0201 => {
                SendMessageW(GetParent(h), 0x0111, CLOSE as usize, 0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

// ---- the modal ----

extern "system" fn proc_(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let md = modal();
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    for f in &md.fields {
                        g.round_rect(FIELD, Some(LINE), f[0] as f32 + 0.5, (f[1] - md.scroll) as f32 + 0.5, (f[2] - f[0]) as f32 - 1.0,
                                     (f[3] - f[1]) as f32 - 1.0, 8.0 * md.scale as f32 / 96.0);
                    }
                    for y in &md.lines {
                        g.line(LINE, 1.0, 0.0, (y - md.scroll) as f32, r[2] as f32, (y - md.scroll) as f32);
                    }
                    SetBkMode(dc, 1);
                    for (rc, text, font, colour) in &md.texts {
                        SelectObject(dc, md.fonts[*font]);
                        SetTextColor(dc, *colour);
                        let mut rr = [rc[0], rc[1] - md.scroll, rc[2], rc[3] - md.scroll];
                        let t = w(text);
                        DrawTextW(dc, t.as_ptr(), -1, &mut rr, 0x10 | 0x800); // word wrap, no prefix
                    }
                });
                0
            }
            0x0014 => 1, // WM_ERASEBKGND: painted in WM_PAINT
            0x0133 => {
                // WM_CTLCOLOREDIT
                static mut FIELD_BRUSH: (u32, isize) = (u32::MAX, 0);
                if FIELD_BRUSH.0 != FIELD {
                    FIELD_BRUSH = (FIELD, CreateSolidBrush(FIELD) as isize);
                }
                SetTextColor(wp as Hdc, TEXT);
                SetBkColor(wp as Hdc, FIELD);
                FIELD_BRUSH.1
            }
            0x0084 => {
                // WM_NCHITTEST: drag by the header
                let r = DefWindowProcW(h, m, wp, lp);
                let mut wr = [0i32; 4];
                GetWindowRect(h, &mut wr);
                let y = (lp >> 16) as i16 as i32 - wr[1];
                if r == 1 && y < 60 * modal().scale / 96 { 2 } else { r }
            }
            0x020A => {
                // WM_MOUSEWHEEL
                let md = modal();
                let mut r = [0i32; 4];
                GetClientRect(h, &mut r);
                let delta = -((wp >> 16) as i16 as i32) * 60 * md.scale / 96 / 120;
                let to = (md.scroll + delta).clamp(0, (md.content - r[3]).max(0));
                if to != md.scroll {
                    ScrollWindowEx(h, 0, md.scroll - to, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(),
                                   std::ptr::null_mut(), 0x1 | 0x2 | 0x4); // children, invalidate, erase
                    md.scroll = to;
                    // the close button stays put: it scrolled with the other children, move it back
                    let close = GetDlgItem(h, CLOSE + 1000);
                    SetWindowPos(close, std::ptr::null_mut(), r[2] - 48 * md.scale / 96, 20 * md.scale / 96, 0, 0, 0x1 | 0x4 | 0x10);
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                0
            }
            0x0111 => {
                let id = (wp & 0xffff) as i32;
                let code = (wp >> 16) as u32;
                if id == CLOSE || id == 1 {
                    DestroyWindow(h); // Escape, Enter or the cross
                } else if id >= FIRST && (code == 0 || code == 0x300 || code == 1) {
                    // a switch or slider (0), EN_CHANGE (0x300), CBN_SELCHANGE (1)
                    save(h, (id - FIRST) as usize);
                }
                0
            }
            0x0010 => {
                DestroyWindow(h);
                0
            }
            0x0002 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

/// Saves option k from its control and re-applies the plugin.
unsafe fn save(h: Hwnd, k: usize) {
    let p = &crate::PLUGINS[modal().plugin];
    let Some(o) = p.options.get(k) else { return };
    let c = GetDlgItem(h, FIRST + k as i32);
    let v = match o.kind {
        Kind::Action(f) => {
            f();
            return;
        }
        Kind::Toggle(_) => if GetWindowLongPtrW(c, -21) != 0 { "1" } else { "0" }.to_string(),
        Kind::Slider(..) => fmt_num(slider(c).value),
        Kind::Choice(_) | Kind::ChoiceFn(_) => {
            let items = match o.kind { Kind::ChoiceFn(f) => f(), Kind::Choice(i) => i, _ => &[] };
            let n = SendMessageW(c, 0x0147, 0, 0); // CB_GETCURSEL
            items.get(n.max(0) as usize).map_or("", |x| x.1).to_string()
        }
        Kind::Text(_) | Kind::Number(_) => {
            let mut buf = [0u16; 1024];
            let n = GetWindowTextW(c, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..n.max(0) as usize]).replace(['\r', '\n'], " ").trim().to_string()
        }
    };
    crate::set_option(&format!("{}.{}", p.name, o.key), &v);
    (p.apply)(crate::enabled(p.name));
    restart_prompt(&format!("Restart Discord to fully apply your {} settings.", p.name));
}

/// Opens the settings modal for plugin `i` (one at a time). Runs on Discord's UI thread (a click handler), with the
/// mouse on the button that opened it: the card behind it is a little to its left.
pub fn open(i: usize) {
    if OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut pos = [0i32; 2];
    unsafe {
        GetCursorPos(&mut pos);
        theme_from(pos[0] - 60, pos[1]);
    }
    std::thread::spawn(move || unsafe {
        run(i);
        *std::ptr::addr_of_mut!(M) = None;
        OPEN.store(false, Ordering::SeqCst);
    });
}

/// Height of `text` wrapped to `width` in `font`.
unsafe fn measure(text: &str, width: i32, font: *mut c_void) -> i32 {
    let dc = GetDC(std::ptr::null_mut());
    let old = SelectObject(dc, font);
    let mut r = [0, 0, width, 0];
    let t = w(text);
    DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x10 | 0x400 | 0x800); // word wrap, calc rect, no prefix
    SelectObject(dc, old);
    ReleaseDC(std::ptr::null_mut(), dc);
    r[3]
}

unsafe fn register(name: &[u16], proc_: extern "system" fn(Hwnd, u32, usize, isize) -> isize, cursor: u16) {
    let wc = WndClass {
        style: 0x8, // CS_DBLCLKS
        proc_, cls_extra: 0, wnd_extra: 0, instance: std::ptr::null_mut(), icon: std::ptr::null_mut(),
        cursor: LoadCursorW(std::ptr::null_mut(), cursor as *const u16), background: std::ptr::null_mut(),
        menu_name: std::ptr::null(), class_name: name.as_ptr(),
    };
    RegisterClassW(&wc); // fails harmlessly if already registered
}

enum Make {
    Switch(bool),
    Slider(f32, f32, f32, f32),
    Edit(&'static str, String, bool),
    Combo(&'static [(&'static str, &'static str)], String),
    Button(&'static str),
}

unsafe fn run(i: usize) {
    let p = &crate::PLUGINS[i];
    let owner = crate::dblclick::main_window();
    let scale = if owner.is_null() { 96 } else { GetDpiForWindow(owner).max(96) } as i32;
    let px = |v: i32| v * scale / 96;
    let (class, switch_class, slider_class, close_class) = (w("PhoxisModal"), w("PhoxisSwitch"), w("PhoxisSlider"), w("PhoxisClose"));
    let button_class = w("PhoxisButton");
    register(&button_class, button_proc, 32649);
    register(&class, proc_, 32512);
    register(&switch_class, switch_proc, 32649); // hand cursor
    register(&slider_class, slider_proc, 32649);
    register(&close_class, close_proc, 32649);
    let face = w("Segoe UI");
    let font = |size: i32, weight: i32| CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    *std::ptr::addr_of_mut!(M) = Some(Modal {
        plugin: i, scale, fonts: [font(18, 600), font(14, 500), font(14, 400), font(12, 400)], texts: vec![], fields: vec![],
        lines: vec![], scroll: 0, content: 0,
    });
    let md = modal();

    // layout, in content coordinates
    let width = px(560);
    let (pad, inner) = (px(24), width - px(48));
    let mut y = px(22);
    md.texts.push(([pad, y, width - px(60), y + px(28)], p.name.to_string(), 0, TEXT));
    y += px(32);
    let dh = measure(p.description, inner, md.fonts[2]);
    md.texts.push(([pad, y, pad + inner, y + dh], p.description.to_string(), 2, MUTED));
    y += dh + px(16);
    md.lines.push(y);
    y += px(16);
    md.texts.push(([pad, y, pad + inner, y + px(20)], "SETTINGS".into(), 3, MUTED));
    y += px(28);
    if p.options.is_empty() {
        let t = "This plugin has no settings: turn it on or off with its switch.";
        md.texts.push(([pad, y, pad + inner, y + px(20)], t.into(), 2, MUTED));
        y += px(28);
    }
    let mut controls = vec![];
    for (k, o) in p.options.iter().enumerate() {
        let value = crate::option(&format!("{}.{}", p.name, o.key)).unwrap_or_default();
        let (title, desc) = o.label.split_once('\n').unwrap_or((o.label, ""));
        let text_w = if matches!(o.kind, Kind::Toggle(_)) { inner - px(70) } else { inner };
        // an action's button already carries its title
        let is_action = matches!(o.kind, Kind::Action(_));
        let mut row_h = 0;
        if !is_action {
            md.texts.push(([pad, y, pad + text_w, y + px(20)], title.into(), 1, TEXT));
            row_h = px(20);
        }
        if !desc.is_empty() {
            let h = measure(desc, text_w, md.fonts[3]);
            md.texts.push(([pad, y + row_h + px(2), pad + text_w, y + row_h + px(2) + h], desc.into(), 3, MUTED));
            row_h += h + px(2);
        }
        let make = match o.kind {
            Kind::Toggle(default) => Make::Switch(if value.is_empty() { default } else { value == "1" }),
            Kind::Slider(min, max, step, default) => Make::Slider(min, max, step, value.parse().unwrap_or(default)),
            Kind::Text(hint) => Make::Edit(hint, value, false),
            Kind::Number(hint) => Make::Edit(hint, value, true),
            Kind::Choice(items) => Make::Combo(items, value),
            Kind::ChoiceFn(f) => Make::Combo(f(), value),
            Kind::Action(_) => Make::Button(title),
        };
        let rect = match make {
            Make::Switch(_) => {
                let r = [pad + inner - px(46), y + (row_h - px(26)).max(0) / 2, px(46), px(26)];
                y += row_h.max(px(26)) + px(18);
                r
            }
            Make::Button(label) => {
                // as wide as its label (bold), at least 150
                let dc = GetDC(std::ptr::null_mut());
                let old = SelectObject(dc, md.fonts[1]);
                let t = w(label);
                let mut size = [0i32; 2];
                GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32 - 1, &mut size);
                SelectObject(dc, old);
                ReleaseDC(std::ptr::null_mut(), dc);
                let gap = if row_h > 0 { px(8) } else { 0 };
                let r = [pad, y + row_h + gap, (size[0] + px(32)).clamp(px(120), inner), px(34)];
                y += row_h + gap + px(34) + px(18);
                r
            }
            Make::Slider(..) => {
                let r = [pad, y + row_h + px(4), inner, px(44)];
                y += row_h + px(64);
                r
            }
            Make::Edit(..) => {
                let top = y + row_h + px(8);
                md.fields.push([pad, top, pad + inner, top + px(40)]);
                y = top + px(40) + px(18);
                [pad + px(12), top + px(11), inner - px(24), px(20)]
            }
            Make::Combo(..) => {
                // the dropdown draws its own box: no painted field behind it
                let top = y + row_h + px(8);
                y = top + px(32) + px(18);
                [pad, top, inner, px(32)]
            }
        };
        controls.push((k, make, rect));
    }
    md.content = y + px(6);

    let mut area = [0u32; 10];
    area[0] = 40;
    GetMonitorInfoW(MonitorFromWindow(owner, 2), &mut area);
    let (wy, wh) = (area[6] as i32, (area[8] - area[6]) as i32);
    let (ax, aw) = (area[5] as i32, (area[7] - area[5]) as i32);
    let height = md.content.min(wh * 85 / 100);
    let (mut cx, mut cy) = (ax + (aw - width) / 2, wy + (wh - height) / 2);
    if !owner.is_null() {
        let mut r = [0i32; 4];
        GetWindowRect(owner, &mut r);
        cx = (r[0] + r[2] - width) / 2;
        cy = ((r[1] + r[3] - height) / 2).max(wy);
    }
    let title = w(&format!("{} settings", p.name));
    // WS_POPUP | WS_CLIPCHILDREN, WS_EX_CONTROLPARENT; DWM gives the rounded corners and the border
    let h = CreateWindowExW(0x0001_0000, class.as_ptr(), title.as_ptr(), 0x8200_0000, cx, cy, width, height, owner,
                            std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    if h.is_null() {
        return;
    }
    let round: u32 = 2;
    DwmSetWindowAttribute(h, 33, &round as *const u32 as *const c_void, 4); // DWMWA_WINDOW_CORNER_PREFERENCE: round
    let border = LINE;
    DwmSetWindowAttribute(h, 34, &border as *const u32 as *const c_void, 4); // DWMWA_BORDER_COLOR
    let dark = DARK as i32;
    DwmSetWindowAttribute(h, 20, &dark as *const i32 as *const c_void, 4);

    let child = |class: &[u16], text: &str, style: u32, r: [i32; 4], id: i32, font: *mut c_void| {
        let t = w(text);
        let c = CreateWindowExW(0, class.as_ptr(), t.as_ptr(), 0x5000_0000 | style, r[0], r[1], r[2], r[3], h,
                                id as isize as *mut c_void, std::ptr::null_mut(), std::ptr::null_mut());
        SendMessageW(c, 0x0030, font as usize, 1); // WM_SETFONT
        c
    };
    child(&close_class, "", 0, [width - px(48), px(20), px(28), px(28)], CLOSE + 1000, md.fonts[2]);
    let mut first: Hwnd = std::ptr::null_mut();
    for (k, make, r) in controls {
        let id = FIRST + k as i32;
        let c = match make {
            Make::Switch(on) => {
                let c = child(&switch_class, "", 0x0001_0000, r, id, md.fonts[2]); // WS_TABSTOP
                SetWindowLongPtrW(c, -21, on as isize);
                c
            }
            Make::Slider(min, max, step, value) => {
                let c = child(&slider_class, "", 0x0001_0000, r, id, md.fonts[2]);
                SetWindowLongPtrW(c, -21, Box::into_raw(Box::new(Slider { min, max, step, value: value.clamp(min, max) })) as isize);
                InvalidateRect(c, std::ptr::null(), 0);
                c
            }
            Make::Edit(hint, value, number) => {
                // WS_TABSTOP | ES_AUTOHSCROLL (+ ES_NUMBER), no border: the rounded box is painted behind it
                let c = child(&w("EDIT"), &value, 0x0001_0000 | 0x80 | if number { 0x2000 } else { 0 }, r, id, md.fonts[2]);
                SendMessageW(c, 0x1501, 1, w(hint).as_ptr() as isize); // EM_SETCUEBANNER
                if DARK {
                    SetWindowTheme(c, w("DarkMode_CFD").as_ptr(), std::ptr::null());
                }
                c
            }
            Make::Button(label) => child(&button_class, label, 0x0001_0000, r, id, md.fonts[1]),
            Make::Combo(items, value) => {
                // CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP; the height includes the open list
                let c = child(&w("COMBOBOX"), "", 0x3 | 0x0020_0000 | 0x0001_0000, [r[0], r[1], r[2], px(240)],
                              id, md.fonts[2]);
                if DARK {
                    SetWindowTheme(c, w("DarkMode_CFD").as_ptr(), std::ptr::null());
                }
                for (n, (label, v)) in items.iter().enumerate() {
                    SendMessageW(c, 0x0143, 0, w(label).as_ptr() as isize); // CB_ADDSTRING
                    if *v == value || (value.is_empty() && n == 0) {
                        SendMessageW(c, 0x014E, n, 0); // CB_SETCURSEL
                    }
                }
                c
            }
        };
        if first.is_null() {
            first = c;
        }
    }
    ShowWindow(h, 5);
    SetForegroundWindow(h);
    SetFocus(if first.is_null() { h } else { first });
    let mut msg: Msg = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        if IsDialogMessageW(h, &mut msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    for f in md.fonts {
        DeleteObject(f);
    }
}

// ---- dropdown menu, like Discord's: a rounded panel of items, a check on the current one ----

struct Menu {
    items: &'static [&'static str],
    current: usize,
    hover: i32,
    picked: Option<usize>,
    scale: i32,
    font: *mut c_void,
}

static mut DROP: Option<Menu> = None;

fn drop_state() -> &'static mut Menu {
    unsafe { (*std::ptr::addr_of_mut!(DROP)).as_mut().unwrap() }
}

extern "system" fn drop_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let d = drop_state();
        let px = |v: i32| v * d.scale / 96;
        let row = |y: i32| if y < px(6) { -1 } else { (y - px(6)) / px(34) };
        match m {
            0x000F => {
                buffered(h, |dc, r| {
                    let g = Gfx::new(dc);
                    g.round_rect(FIELD, Some(LINE), 0.5, 0.5, r[2] as f32 - 1.0, r[3] as f32 - 1.0, px(8) as f32);
                    for (k, item) in d.items.iter().enumerate() {
                        let top = px(6) + px(34) * k as i32;
                        if k as i32 == d.hover {
                            g.round_rect(LINE, None, px(6) as f32, top as f32, (r[2] - px(12)) as f32, px(32) as f32, px(4) as f32);
                        }
                        if k == d.current {
                            let (x, y, s) = (px(18) as f32, (top + px(16)) as f32, px(5) as f32);
                            g.line(TEXT, 2.0, x - s, y, x - s / 3.0, y + s * 0.8);
                            g.line(TEXT, 2.0, x - s / 3.0, y + s * 0.8, x + s, y - s * 0.7);
                        }
                        SelectObject(dc, d.font);
                        SetBkMode(dc, 1);
                        SetTextColor(dc, TEXT);
                        let mut rr = [px(32), top, r[2] - px(8), top + px(32)];
                        let t = w(item);
                        DrawTextW(dc, t.as_ptr(), -1, &mut rr, 0x4 | 0x20); // vertically centred, single line
                    }
                });
                0
            }
            0x0014 => 1,
            0x0200 => {
                let k = row((lp >> 16) as i16 as i32);
                let k = if (0..d.items.len() as i32).contains(&k) { k } else { -1 };
                if k != d.hover {
                    d.hover = k;
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                0
            }
            0x0202 => {
                let k = row((lp >> 16) as i16 as i32);
                if (0..d.items.len() as i32).contains(&k) {
                    d.picked = Some(k as usize);
                }
                DestroyWindow(h);
                0
            }
            0x0006 if wp & 0xffff == 0 => {
                // WM_ACTIVATE, deactivated: a click elsewhere closes it
                DestroyWindow(h);
                0
            }
            0x0100 if wp == 0x1b => {
                DestroyWindow(h);
                0
            }
            0x0002 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

/// Shows a dropdown of `items` under the screen point `at` (where its button was clicked); blocks until an item is
/// picked or the menu is dismissed. Call it off Discord's UI thread.
pub fn dropdown(items: &'static [&'static str], current: usize, at: [i32; 2]) -> Option<usize> {
    unsafe {
        theme_from(at[0] - px_at(at, 70), at[1]); // the page beside the button
        let owner = crate::dblclick::main_window();
        let scale = if owner.is_null() { 96 } else { GetDpiForWindow(owner).max(96) } as i32;
        let px = |v: i32| v * scale / 96;
        let face = w("Segoe UI");
        let font = CreateFontW(-px(15), 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        *std::ptr::addr_of_mut!(DROP) = Some(Menu { items, current, hover: -1, picked: None, scale, font });
        let class = w("PhoxisDropdown");
        register(&class, drop_proc, 32512);
        let (wd, ht) = (px(170), px(12) + px(34) * items.len() as i32);
        // WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_TOPMOST
        let h = CreateWindowExW(0x80 | 0x8, class.as_ptr(), std::ptr::null(), 0x8000_0000, at[0] - px(50), at[1] + px(24), wd, ht, owner,
                                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        if h.is_null() {
            return None;
        }
        let round: u32 = 2;
        DwmSetWindowAttribute(h, 33, &round as *const u32 as *const c_void, 4);
        let border = LINE;
        DwmSetWindowAttribute(h, 34, &border as *const u32 as *const c_void, 4);
        ShowWindow(h, 5);
        SetForegroundWindow(h);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DeleteObject(font);
        (*std::ptr::addr_of_mut!(DROP)).take().and_then(|d| d.picked)
    }
}

/// px(v) at the DPI of Discord's window.
fn px_at(_: [i32; 2], v: i32) -> i32 {
    let owner = crate::dblclick::main_window();
    let scale = if owner.is_null() { 96 } else { unsafe { GetDpiForWindow(owner) }.max(96) } as i32;
    v * scale / 96
}

// ---- toast: a small Discord-styled notice in the bottom right corner of Discord's window ----

#[link(name = "user32")]
extern "system" {
    fn PostMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> i32;
}

/// Toasts on screen, so new ones stack above the old.
static TOASTS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

struct Toast {
    title: Vec<u16>,
    text: Vec<u16>,
    bold: *mut c_void,
    font: *mut c_void,
    scale: i32,
}

thread_local! {
    static TOAST: std::cell::RefCell<Option<Toast>> = const { std::cell::RefCell::new(None) };
}

extern "system" fn toast_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                TOAST.with(|t| {
                    let t = t.borrow();
                    let Some(t) = t.as_ref() else { return };
                    let px = |v: i32| v * t.scale / 96;
                    buffered(h, |dc, r| {
                        let g = Gfx::new(dc);
                        g.round_rect(FIELD, Some(LINE), 0.5, 0.5, r[2] as f32 - 1.0, r[3] as f32 - 1.0, px(8) as f32);
                        g.round_rect(BLURPLE, None, px(8) as f32, px(12) as f32, px(4) as f32, (r[3] - px(24)) as f32, px(2) as f32);
                        SetBkMode(dc, 1);
                        SelectObject(dc, t.bold);
                        SetTextColor(dc, TEXT);
                        let mut rr = [px(22), px(10), r[2] - px(12), px(32)];
                        DrawTextW(dc, t.title.as_ptr(), -1, &mut rr, 0x20 | 0x8000); // single line, end ellipsis
                        SelectObject(dc, t.font);
                        SetTextColor(dc, MUTED);
                        let mut rr = [px(22), px(32), r[2] - px(12), r[3] - px(8)];
                        DrawTextW(dc, t.text.as_ptr(), -1, &mut rr, 0x10); // word wrap
                    });
                });
                0
            }
            0x0014 => 1,
            0x0202 => {
                DestroyWindow(h); // a click dismisses it
                0
            }
            0x0002 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

/// Shows a notice like Discord's in-app ones for 8 seconds (a click closes it sooner). Returns at once.
pub fn toast(title: &str, text: &str) {
    let (title, text) = (w(title), w(text));
    std::thread::spawn(move || unsafe {
        // notices found at startup (removals while Discord was closed) wait for Discord's window, then show in it
        for _ in 0..30 {
            if !crate::dblclick::main_window().is_null() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let owner = crate::dblclick::main_window();
        let mut r = [0i32; 4];
        if owner.is_null() || GetWindowRect(owner, &mut r) == 0 {
            // no Discord window yet: the primary screen's bottom right
            r = [0, 0, 1920, 1080];
        }
        let scale = if owner.is_null() { 96 } else { GetDpiForWindow(owner).max(96) } as i32;
        let px = |v: i32| v * scale / 96;
        theme_from(r[2] - px(20), r[3] - px(20));
        let face = w("Segoe UI");
        let bold = CreateFontW(-px(15), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let font = CreateFontW(-px(14), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        TOAST.with(|t| *t.borrow_mut() = Some(Toast { title, text, bold, font, scale }));
        let class = w("PhoxisToast");
        register(&class, toast_proc, 32649); // hand cursor: it can be clicked away
        let (wd, ht) = (px(340), px(84));
        let slot = TOASTS.fetch_add(1, Ordering::SeqCst);
        let (x, y) = (r[2] - wd - px(20), r[3] - ht - px(20) - slot * (ht + px(10)));
        // WS_POPUP; WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE
        let h = CreateWindowExW(0x80 | 0x8 | 0x0800_0000, class.as_ptr(), std::ptr::null(), 0x8000_0000, x, y, wd, ht, owner,
                                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        if !h.is_null() {
            let round: u32 = 2;
            DwmSetWindowAttribute(h, 33, &round as *const u32 as *const c_void, 4);
            ShowWindow(h, 4); // SW_SHOWNOACTIVATE
            let hh = h as usize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(8));
                PostMessageW(hh as Hwnd, 0x0010, 0, 0); // WM_CLOSE (DefWindowProc destroys it)
            });
            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        TOASTS.fetch_sub(1, Ordering::SeqCst);
        DeleteObject(bold);
        DeleteObject(font);
    });
}

// ---- restart banner: "Restart Discord to apply ..." with Restart and Later, at the top of Discord's window ----

static BANNER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// New text for an open banner (WM_BANNER_TEXT tells it to pick this up and repaint).
static BANNER_TEXT: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);
const WM_BANNER_TEXT: u32 = 0x8051;

thread_local! {
    static BANNER_STATE: std::cell::RefCell<Option<(Vec<u16>, *mut c_void, *mut c_void, i32, i32)>> = const { std::cell::RefCell::new(None) };
}

/// (Restart button, Later button) rectangles in a banner of client size `r`.
fn banner_buttons(r: [i32; 4], scale: i32) -> ([i32; 4], [i32; 4]) {
    let px = |v: i32| v * scale / 96;
    let (bw, bh) = (px(84), px(32));
    let top = (r[3] - bh) / 2;
    let restart = [r[2] - px(12) - bw, top, r[2] - px(12), top + bh];
    let later = [restart[0] - px(8) - bw, top, restart[0] - px(8), top + bh];
    (restart, later)
}

extern "system" fn banner_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                BANNER_STATE.with(|b| {
                    let b = b.borrow();
                    let Some((text, bold, font, scale, hover)) = b.as_ref() else { return };
                    let px = |v: i32| v * scale / 96;
                    buffered(h, |dc, r| {
                        let (restart, later) = banner_buttons(r, *scale);
                        let g = Gfx::new(dc);
                        g.round_rect(FIELD, Some(LINE), 0.5, 0.5, r[2] as f32 - 1.0, r[3] as f32 - 1.0, px(8) as f32);
                        let rect = |q: [i32; 4]| (q[0] as f32, q[1] as f32, (q[2] - q[0]) as f32, (q[3] - q[1]) as f32);
                        let (x, y, w2, h2) = rect(later);
                        g.round_rect(if *hover == 1 { LINE } else { FIELD }, Some(LINE), x, y, w2, h2, px(4) as f32);
                        let (x, y, w2, h2) = rect(restart);
                        g.round_rect(BLURPLE, None, x, y, w2, h2, px(4) as f32);
                        drop(g);
                        SetBkMode(dc, 1);
                        SelectObject(dc, *font);
                        SetTextColor(dc, TEXT);
                        let mut tr = [px(16), 0, later[0] - px(12), r[3]];
                        DrawTextW(dc, text.as_ptr(), -1, &mut tr, 0x4 | 0x20 | 0x8000); // centred vertically, one line, ellipsis
                        SelectObject(dc, *bold);
                        let mut lr = later;
                        DrawTextW(dc, w("Later").as_ptr(), -1, &mut lr, 0x1 | 0x4 | 0x20);
                        SetTextColor(dc, 0x00ff_ffff);
                        let mut rr = restart;
                        DrawTextW(dc, w("Restart").as_ptr(), -1, &mut rr, 0x1 | 0x4 | 0x20);
                    });
                });
                0
            }
            0x0014 => 1,
            WM_BANNER_TEXT => {
                if let Some(t) = BANNER_TEXT.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    BANNER_STATE.with(|b| if let Some(s) = b.borrow_mut().as_mut() { s.0 = t });
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                0
            }
            0x0200 | 0x0202 => {
                let (x, y) = ((lp & 0xffff) as i16 as i32, (lp >> 16) as i16 as i32);
                let mut r = [0i32; 4];
                GetClientRect(h, &mut r);
                let scale = BANNER_STATE.with(|b| b.borrow().as_ref().map_or(96, |s| s.3));
                let (restart, later) = banner_buttons(r, scale);
                let inside = |q: [i32; 4]| x >= q[0] && x < q[2] && y >= q[1] && y < q[3];
                if m == 0x0202 {
                    if inside(restart) {
                        crate::restart_discord();
                    } else if inside(later) {
                        DestroyWindow(h);
                    }
                } else {
                    let hover = if inside(later) { 1 } else if inside(restart) { 2 } else { 0 };
                    let changed = BANNER_STATE.with(|b| b.borrow_mut().as_mut().map_or(false, |s| std::mem::replace(&mut s.4, hover) != hover));
                    if changed {
                        InvalidateRect(h, std::ptr::null(), 0);
                    }
                }
                0
            }
            0x0002 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

/// Asks to restart Discord: a banner across the top of Discord's window until Restart or Later is clicked. A newer
/// banner replaces an open one.
pub fn restart_prompt(text: &str) {
    let text = w(text);
    let open = BANNER.load(Ordering::SeqCst);
    if open != 0 {
        // already showing: just change its text, no new window (no flicker)
        *BANNER_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
        unsafe { PostMessageW(open as Hwnd, WM_BANNER_TEXT, 0, 0) };
        return;
    }
    std::thread::spawn(move || unsafe {
        let owner = crate::dblclick::main_window();
        let mut r = [0i32; 4];
        if owner.is_null() || GetWindowRect(owner, &mut r) == 0 {
            return;
        }
        let scale = GetDpiForWindow(owner).max(96) as i32;
        let px = |v: i32| v * scale / 96;
        theme_from(r[0] + px(400), r[1] + px(60));
        let face = w("Segoe UI");
        let bold = CreateFontW(-px(14), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let font = CreateFontW(-px(15), 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        BANNER_STATE.with(|b| *b.borrow_mut() = Some((text, bold, font, scale, 0)));
        let class = w("PhoxisBanner");
        register(&class, banner_proc, 32512);
        let wd = px(620).min(r[2] - r[0] - px(40));
        let ht = px(52);
        // inside Discord's settings modal, just under its title row
        let (x, y) = (r[0] + (r[2] - r[0] - wd) / 2, r[1] + (r[3] - r[1]) * 9 / 100);
        // WS_POPUP; WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE; owned by Discord's window, so it stays above it only
        let h = CreateWindowExW(0x80 | 0x0800_0000, class.as_ptr(), std::ptr::null(), 0x8000_0000, x, y, wd, ht, owner,
                                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        if !h.is_null() {
            BANNER.store(h as usize, Ordering::SeqCst);
            let round: u32 = 2;
            DwmSetWindowAttribute(h, 33, &round as *const u32 as *const c_void, 4);
            ShowWindow(h, 4); // SW_SHOWNOACTIVATE
            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = BANNER.compare_exchange(h as usize, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        DeleteObject(bold);
        DeleteObject(font);
    });
}
