//! Phoxis's separate windows, for what can't be drawn inside Discord or when a plugin's "Classic window" option is on:
//! the Plugins page's filter dropdown, classic notices (toasts) and the classic media player (player.rs). Borderless
//! windows owned by Discord's, each on its own thread; colours come from Discord's current theme, read off the screen.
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
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(h: Hwnd) -> i32;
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
    fn SetCapture(h: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn ShowWindow(h: Hwnd, cmd: i32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(c: u32) -> *mut c_void;
    fn SetTextColor(dc: Hdc, c: u32) -> u32;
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

// ---- colours (0x00BBGGRR), from Discord's theme when a window opens; see `theme_from` ----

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

// ---- window class registration (the dropdown, toasts and the classic media player) ----

unsafe fn register(name: &[u16], proc_: extern "system" fn(Hwnd, u32, usize, isize) -> isize, cursor: u16) {
    let wc = WndClass {
        style: 0x8, // CS_DBLCLKS
        proc_, cls_extra: 0, wnd_extra: 0, instance: std::ptr::null_mut(), icon: std::ptr::null_mut(),
        cursor: LoadCursorW(std::ptr::null_mut(), cursor as *const u16), background: std::ptr::null_mut(),
        menu_name: std::ptr::null(), class_name: name.as_ptr(),
    };
    RegisterClassW(&wc); // fails harmlessly if already registered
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
    if !crate::classic("RelationshipNotifier") && crate::host_child_available() {
        return crate::native::notice(title, text); // above the user panel, inside Discord
    }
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
