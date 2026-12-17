//! MediaPlayer: a now-playing card above the user panel (cover, title, artist, progress, previous / play / next,
//! shuffle, repeat, the app's volume and a button that shows the app). What is playing comes from media.ps1: Cider's
//! local API when allowed, else Windows' media sessions (Spotify's first, then whatever Windows calls current).
//! The card is a borderless window owned by Discord's, placed from where UI Automation finds the user panel.
use super::*;
use std::sync::Mutex;
use std::time::Instant;

pub const OPTIONS: &[crate::Opt] = &[
    crate::opt("cider", "Cider\nUses Cider's own API: the first time, Cider asks you to allow Phoxis (asked once, then remembered)", Kind::Toggle(true)),
    crate::opt("ciderName", "Show Cider as\nThe name on the card's \"Playing on\" button", Kind::Choice(&[("Cider", "Cider"), ("Apple Music", "Apple Music")])),
    crate::opt("spotify", "Spotify\nShown first whenever it is playing", Kind::Toggle(true)),
    crate::opt("others", "Other apps\nBrowsers, media players and anything else Windows sees playing", Kind::Toggle(true)),
    crate::opt("forgetCider", "Ask Cider again", Kind::Action(forget_cider)),
];

#[link(name = "user32")]
extern "system" {
    fn SetTimer(h: Hwnd, id: usize, ms: u32, f: *const c_void) -> usize;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h2: i32, f: u32) -> i32;
    fn IsIconic(h: Hwnd) -> i32;
    fn IsWindowVisible(h: Hwnd) -> i32;
    fn TrackMouseEvent(t: *mut [u32; 6]) -> i32;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdipLoadImageFromFile(path: *const u16, img: *mut *mut c_void) -> i32;
    fn GdipDrawImageRectI(g: *mut c_void, img: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32;
    fn GdipDisposeImage(img: *mut c_void) -> i32;
    fn GdipSetClipPath(g: *mut c_void, p: *mut c_void, mode: i32) -> i32;
    fn GdipAddPathLine(p: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipStartPathFigure(p: *mut c_void) -> i32;
    fn GdipSetPenStartCap(p: *mut c_void, cap: i32) -> i32;
    fn GdipSetPenEndCap(p: *mut c_void, cap: i32) -> i32;
    fn GdipSetPenLineJoin(p: *mut c_void, join: i32) -> i32;
}

/// The "open app" icon: a rounded square open at its top right, with an arrow leaving through the gap; drawn in a
/// `size` box at (x, y) with round strokes.
unsafe fn open_icon(g: &Gfx, color: u32, x: f32, y: f32, size: f32) {
    let u = |v: f32| v / 24.0 * size; // drawn on a 24-unit grid
    let mut p = std::ptr::null_mut();
    GdipCreatePath(0, &mut p);
    let r = u(4.0);
    GdipAddPathLine(p, x + u(11.0), y + u(4.0), x + u(4.0) + r, y + u(4.0));
    GdipAddPathArc(p, x + u(4.0), y + u(4.0), 2.0 * r, 2.0 * r, 270.0, -90.0);
    GdipAddPathLine(p, x + u(4.0), y + u(4.0) + r, x + u(4.0), y + u(20.0) - r);
    GdipAddPathArc(p, x + u(4.0), y + u(20.0) - 2.0 * r, 2.0 * r, 2.0 * r, 180.0, -90.0);
    GdipAddPathLine(p, x + u(4.0) + r, y + u(20.0), x + u(20.0) - r, y + u(20.0));
    GdipAddPathArc(p, x + u(20.0) - 2.0 * r, y + u(20.0) - 2.0 * r, 2.0 * r, 2.0 * r, 90.0, -90.0);
    GdipAddPathLine(p, x + u(20.0), y + u(20.0) - r, x + u(20.0), y + u(13.0));
    GdipStartPathFigure(p);
    GdipAddPathLine(p, x + u(11.5), y + u(12.5), x + u(20.0), y + u(4.0)); // the arrow
    GdipStartPathFigure(p);
    GdipAddPathLine(p, x + u(14.0), y + u(4.0), x + u(20.0), y + u(4.0));
    GdipAddPathLine(p, x + u(20.0), y + u(4.0), x + u(20.0), y + u(10.0));
    let mut pen = std::ptr::null_mut();
    GdipCreatePen1(argb(color), u(2.2), 2, &mut pen);
    GdipSetPenStartCap(pen, 2); // round
    GdipSetPenEndCap(pen, 2);
    GdipSetPenLineJoin(pen, 2);
    GdipDrawPath(g.0, pen, p);
    GdipDeletePen(pen);
    GdipDeletePath(p);
}

/// What is playing, as the helper last said.
#[derive(Default, Clone)]
struct Now {
    app: String,
    title: String,
    artist: String,
    playing: bool,
    pos: i64,
    dur: i64,
    shuffle: i32, // -1: the app can't
    repeat: i32,  // -1: the app can't; 0 off, 1 one, 2 all
    vol: i32,     // -1: unknown
    art: String,
    win: usize,
    seek: bool,
    at: Option<Instant>,
}

impl Now {
    fn position(&self) -> i64 {
        let gone = if self.playing { self.at.map_or(0, |t| t.elapsed().as_millis() as i64) } else { 0 };
        (self.pos + gone).min(self.dur.max(0))
    }
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);
/// The user panel: (account's left, account's top, settings' right, mute's top) relative to Discord's window, and
/// whether it is on top (not under a settings page or popup).
static PANEL: Mutex<Option<([i32; 4], bool)>> = Mutex::new(None);
static HELPER: Mutex<Option<std::process::Child>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);
const WM_NOW: u32 = 0x8060;
static WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn forget_cider() {
    crate::set_option("MediaPlayer.ciderToken", "");
    stop_helper();
    start_helper();
}

pub fn apply(on: bool) {
    if on {
        stop_helper(); // settings changed: start again with them
        start_helper();
        if !STARTED.swap(true, Ordering::SeqCst) {
            std::thread::spawn(|| unsafe { run_window() });
        }
    } else {
        stop_helper();
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    repaint();
}

fn repaint() {
    let h = WINDOW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as Hwnd, WM_NOW, 0, 0) };
    }
}

/// From the UI Automation helper: "X Y W H" of the account, settings and mute buttons, on screen, and whether the
/// panel is what is at the mute button's place.
pub fn set_panel(account: [i32; 4], settings: [i32; 4], mute_top: i32, on_top: bool) {
    let owner = crate::dblclick::main_window();
    let mut r = [0i32; 4];
    if owner.is_null() || unsafe { GetWindowRect(owner, &mut r) } == 0 {
        return;
    }
    let rel = [account[0] - r[0], account[1] - r[3], settings[0] + settings[2] - r[0], mute_top - r[3]];
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        crate::log(&format!("MediaPlayer: found the user panel (on top: {on_top})"));
    }
    *PANEL.lock().unwrap_or_else(|e| e.into_inner()) = Some((rel, on_top));
    repaint();
}

fn start_helper() {
    let mut h = HELPER.lock().unwrap_or_else(|e| e.into_inner());
    if h.is_some() {
        return;
    }
    use std::os::windows::process::CommandExt;
    let art = crate::home().join("cache").join("media");
    // run from a file: the script's quotes don't survive being passed on the command line
    let script = crate::home().join("cache").join("media.ps1");
    let _ = std::fs::create_dir_all(&art);
    let _ = std::fs::write(&script, include_str!("media.ps1"));
    let child = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .env("PHOXIS_CIDER", if crate::option("MediaPlayer.cider").as_deref() == Some("0") { "0" } else { "1" })
        .env("PHOXIS_SPOTIFY", if crate::option("MediaPlayer.spotify").as_deref() == Some("0") { "0" } else { "1" })
        .env("PHOXIS_CIDER_NAME", crate::option("MediaPlayer.ciderName").unwrap_or_else(|| "Cider".into()))
        .env("PHOXIS_OTHERS", if crate::option("MediaPlayer.others").as_deref() == Some("0") { "0" } else { "1" })
        .env("PHOXIS_CIDER_TOKEN", crate::option("MediaPlayer.ciderToken").unwrap_or_default())
        .env("PHOXIS_ART", art)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::fs::File::create(crate::home().join("cache").join("media.err")).map_or(std::process::Stdio::null(), Into::into))
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
    let Ok(mut child) = child else { return crate::log("MediaPlayer: helper didn't start") };
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(t) = line.strip_prefix("token ") {
                crate::set_option("MediaPlayer.ciderToken", t);
                crate::log("MediaPlayer: Cider allowed Phoxis");
                continue;
            }
            let now = parse(&line);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                crate::log(&format!("MediaPlayer: first report understood: {}", now.is_some()));
            }
            *NOW.lock().unwrap_or_else(|e| e.into_inner()) = now;
            repaint();
        }
    });
    *h = Some(child);
}

fn stop_helper() {
    if let Some(mut c) = HELPER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = c.kill();
    }
}

fn parse(line: &str) -> Option<Now> {
    use crate::json::{raw_field, str_field};
    let num = |k: &str| raw_field(line, k).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(-1);
    let title = str_field(line, "title").unwrap_or_default();
    if str_field(line, "src").unwrap_or_default().is_empty() || title.is_empty() {
        return None;
    }
    Some(Now {
        app: str_field(line, "app").unwrap_or_default(),
        title,
        artist: str_field(line, "artist").unwrap_or_default(),
        playing: raw_field(line, "playing").is_some_and(|v| v.trim() == "true"),
        pos: num("pos").max(0),
        dur: num("dur").max(0),
        shuffle: num("shuffle") as i32,
        repeat: num("repeat") as i32,
        vol: num("vol") as i32,
        art: str_field(line, "art").unwrap_or_default(),
        win: num("win").max(0) as usize,
        seek: num("seek") == 1,
        at: Some(Instant::now()),
    })
}

#[cfg(test)]
#[test]
fn parses_report() {
    let n = parse(r#"{"src":"system","app":"Brave Browser","title":"T","artist":"A","playing":true,"pos":5,"dur":10,"shuffle":-1,"repeat":-1,"vol":100,"art":"C:\\x","win":5,"seek":1}"#).unwrap();
    assert!(n.playing && n.dur == 10 && n.vol == 100 && n.shuffle == -1 && n.art == "C:\\x");
}

fn send(cmd: &str) {
    use std::io::Write;
    if let Some(c) = HELPER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if let Some(i) = c.stdin.as_mut() {
            let _ = writeln!(i, "{cmd}");
        }
    }
}

// ---- the card ----

const HEIGHT: i32 = 128;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Prev,
    Play,
    Next,
    Shuffle,
    Repeat,
    Volume,
    Open,
    Bar,
}

struct Card {
    scale: i32,
    bold: *mut c_void,
    font: *mut c_void,
    small: *mut c_void,
    icons: *mut c_void,
    hover: Part,
    /// showing the volume slider in place of the progress bar
    volume: bool,
    /// a drag on the bar: its value 0..1
    drag: Option<f32>,
    cover: *mut c_void,
    cover_key: String,
    themed: bool,
}

thread_local! {
    static CARD: std::cell::RefCell<Option<Card>> = const { std::cell::RefCell::new(None) };
}

fn fmt_time(ms: i64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Where each part is, for a card `width` wide (unscaled units).
fn layout(width: i32, app_w: i32) -> Vec<(Part, [i32; 4])> {
    let row = 88;
    let mut v = vec![
        (Part::Volume, [width - 36, 10, width - 8, 38]),
        (Part::Bar, [8, 62, width - 92, 80]),
    ];
    for (i, p) in [Part::Prev, Part::Play, Part::Next, Part::Shuffle, Part::Repeat].into_iter().enumerate() {
        let x = 6 + i as i32 * 32;
        v.push((p, [x, row, x + 30, row + 30]));
    }
    v.push((Part::Open, [width - 8 - app_w, row + 1, width - 8, row + 29]));
    v
}

/// The app button's text and width (unscaled) on a card `width` wide: "Playing on X", or just "X" when that is too
/// long to leave room for the controls.
unsafe fn app_label(dc: Hdc, font: *mut c_void, scale: i32, n: &Now, width: i32) -> (String, i32) {
    let app = if n.app.is_empty() { "your device" } else { &n.app };
    let room = width - 180;
    let old = SelectObject(dc, font);
    let mut out = (String::new(), 0);
    for label in [format!("Playing on {app}"), app.to_string()] {
        let t = w(&label);
        let mut size = [0i32; 2];
        GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32 - 1, &mut size);
        out = (label, (size[0] * 96 / scale + 38).min(room));
        if size[0] * 96 / scale + 38 <= room {
            break;
        }
    }
    SelectObject(dc, old);
    out
}

unsafe fn paint(h: Hwnd, c: &mut Card, n: &Now) {
    let px = |v: i32| v * c.scale / 96;
    buffered(h, |dc, r| {
        let width = r[2] * 96 / c.scale;
        let g = Gfx::new(dc);
        g.round_rect(FIELD, Some(LINE), 0.5, 0.5, r[2] as f32 - 1.0, r[3] as f32 - 1.0, px(8) as f32);
        // cover, clipped to rounded corners
        if c.cover_key != n.art {
            if !c.cover.is_null() {
                GdipDisposeImage(c.cover);
                c.cover = std::ptr::null_mut();
            }
            c.cover_key = n.art.clone();
            if !n.art.is_empty() {
                GdipLoadImageFromFile(w(&n.art).as_ptr(), &mut c.cover);
            }
        }
        let (ax, ay, ad) = (px(8), px(8), px(48));
        g.round_rect(LINE, None, ax as f32, ay as f32, ad as f32, ad as f32, px(6) as f32);
        if !c.cover.is_null() {
            let mut p = std::ptr::null_mut();
            GdipCreatePath(0, &mut p);
            let d = px(12) as f32;
            let (x, y, s) = (ax as f32, ay as f32, ad as f32);
            GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, x + s - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, x + s - d, y + s - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, x, y + s - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
            GdipSetClipPath(g.0, p, 0);
            GdipDrawImageRectI(g.0, c.cover, ax, ay, ad, ad);
            GdipDeletePath(p);
        }
        drop(g);
        let g = Gfx::new(dc);
        SetBkMode(dc, 1);
        let text = |s: &str, font: *mut c_void, color: u32, mut rr: [i32; 4], flags: u32| {
            SelectObject(dc, font);
            SetTextColor(dc, color);
            let s = w(s);
            DrawTextW(dc, s.as_ptr(), -1, &mut rr, flags);
        };
        const LEFT: u32 = 0x4 | 0x20 | 0x8000; // centred vertically, one line, end ellipsis
        const MID: u32 = 0x1 | 0x4 | 0x20;
        let right_edge = if n.vol >= 0 { width - 40 } else { width - 8 };
        text(&n.title, c.bold, TEXT, [px(64), px(10), px(right_edge), px(30)], LEFT);
        text(&n.artist, c.font, MUTED, [px(64), px(31), px(right_edge), px(50)], LEFT);

        let (label, app_w) = app_label(dc, c.small, c.scale, n, width);
        for (part, q) in layout(width, app_w) {
            let q = [px(q[0]), px(q[1]), px(q[2]), px(q[3])];
            let can = match part {
                Part::Shuffle => n.shuffle >= 0,
                Part::Repeat => n.repeat >= 0,
                Part::Volume => n.vol >= 0,
                _ => true,
            };
            if !can {
                continue;
            }
            let (x, y, w2, h2) = (q[0] as f32, q[1] as f32, (q[2] - q[0]) as f32, (q[3] - q[1]) as f32);
            if part == Part::Bar {
                // progress (or volume) bar, with the time (or percent) to its right
                let frac = c.drag.unwrap_or(if c.volume {
                    n.vol.max(0) as f32 / 100.0
                } else if n.dur > 0 {
                    n.position() as f32 / n.dur as f32
                } else {
                    0.0
                });
                let mid = y + h2 / 2.0;
                g.round_rect(LINE, None, x, mid - px(2) as f32, w2, px(4) as f32, px(2) as f32);
                g.round_rect(if c.hover == Part::Bar { BLURPLE } else { TEXT }, None, x, mid - px(2) as f32, (w2 * frac.clamp(0.0, 1.0)).max(px(4) as f32), px(4) as f32, px(2) as f32);
                if c.hover == Part::Bar || c.drag.is_some() {
                    g.circle(TEXT, x + w2 * frac.clamp(0.0, 1.0) - px(5) as f32, mid - px(5) as f32, px(10) as f32);
                }
                let t = if c.volume {
                    format!("Volume {}%", (frac * 100.0).round() as i32)
                } else {
                    let p = c.drag.map_or(n.position(), |f| (f * n.dur as f32) as i64);
                    format!("{} / {}", fmt_time(p), fmt_time(n.dur))
                };
                text(&t, c.small, MUTED, [q[2] + px(6), q[1], r[2] - px(8), q[3]], 0x2 | 0x4 | 0x20);
                continue;
            }
            if c.hover == part {
                g.round_rect(LINE, None, x, y, w2, h2, px(4) as f32);
            }
            let active = match part {
                Part::Shuffle => n.shuffle == 1,
                Part::Repeat => n.repeat > 0,
                Part::Volume => c.volume,
                _ => false,
            };
            let color = if active { BLURPLE } else { TEXT };
            let glyph = match part {
                Part::Prev => "\u{E892}",
                Part::Play => if n.playing { "\u{E769}" } else { "\u{E768}" },
                Part::Next => "\u{E893}",
                Part::Shuffle => "\u{E8B1}",
                Part::Repeat => if n.repeat == 1 { "\u{E8ED}" } else { "\u{E8EE}" },
                Part::Volume => if n.vol == 0 { "\u{E74F}" } else { "\u{E767}" },
                Part::Open => "",
                _ => "",
            };
            if part == Part::Open {
                if c.hover != part {
                    g.round_rect(FIELD, Some(LINE), x, y, w2, h2, px(4) as f32);
                }
                open_icon(&g, TEXT, (q[0] + px(7)) as f32, (q[1] + (q[3] - q[1] - px(18)) / 2) as f32, px(18) as f32);
                text(&label, c.small, TEXT, [q[0] + px(28), q[1], q[2] - px(6), q[3]], LEFT);
            } else {
                text(glyph, c.icons, color, q, MID);
            }
        }
    });
}

unsafe fn part_at(h: Hwnd, c: &Card, n: &Now, x: i32, y: i32) -> (Part, [i32; 4]) {
    let mut r = [0i32; 4];
    GetClientRect(h, &mut r);
    let dc = GetDC(h);
    let (_, app_w) = app_label(dc, c.small, c.scale, n, r[2] * 96 / c.scale);
    ReleaseDC(h, dc);
    let (ux, uy) = (x * 96 / c.scale, y * 96 / c.scale);
    for (p, q) in layout(r[2] * 96 / c.scale, app_w) {
        if ux >= q[0] && ux < q[2] && uy >= q[1] && uy < q[3] {
            let can = match p {
                Part::Shuffle => n.shuffle >= 0,
                Part::Repeat => n.repeat >= 0,
                Part::Volume => n.vol >= 0,
                Part::Bar => true,
                _ => true,
            };
            if can {
                return (p, q.map(|v| v * c.scale / 96));
            }
        }
    }
    (Part::None, [0; 4])
}

fn now() -> Option<Now> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Shows or hides the card and keeps it just above the user panel.
unsafe fn place(h: Hwnd) {
    let owner = crate::dblclick::main_window();
    let panel = *PANEL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = [0i32; 4];
    let show = crate::enabled("MediaPlayer")
        && now().is_some()
        && !owner.is_null()
        && IsIconic(owner) == 0
        && IsWindowVisible(owner) != 0
        && GetWindowRect(owner, &mut r) != 0
        && panel.is_some_and(|p| p.1);
    if !show {
        ShowWindow(h, 0);
        CARD.with(|c| if let Some(c) = c.borrow_mut().as_mut() { c.themed = false });
        return;
    }
    let (p, _) = panel.unwrap();
    let scale = GetDpiForWindow(owner).max(96) as i32;
    let px = |v: i32| v * scale / 96;
    let (left, right) = (r[0] + p[0] - px(8), r[0] + p[2] + px(8));
    let bottom = r[3] + p[1] - px(16);
    CARD.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            if !c.themed {
                theme_from(r[0] + p[0] - px(4), r[3] + p[1] + px(21)); // the panel's own colour, beside the avatar
                c.themed = true;
            }
            c.scale = scale;
        }
    });
    // SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW
    SetWindowPos(h, std::ptr::null_mut(), left, bottom - px(HEIGHT), right - left, px(HEIGHT), 0x10 | 0x4 | 0x40);
}

fn bar_value(q: [i32; 4], x: i32) -> f32 {
    ((x - q[0]) as f32 / (q[2] - q[0]).max(1) as f32).clamp(0.0, 1.0)
}

extern "system" fn card_proc(h: Hwnd, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let (x, y) = ((lp & 0xffff) as i16 as i32, (lp >> 16) as i16 as i32);
        match m {
            0x000F => {
                let n = now().unwrap_or_default();
                CARD.with(|c| if let Some(c) = c.borrow_mut().as_mut() { paint(h, c, &n) });
                0
            }
            0x0014 => 1,
            0x0021 => 3, // WM_MOUSEACTIVATE: MA_NOACTIVATE, Discord keeps focus
            0x0113 => {
                // WM_TIMER: follow Discord's window, tick the progress, and every 0.8 s ask where the panel is
                place(h);
                if wp == 2 && crate::enabled("MediaPlayer") {
                    let owner = crate::dblclick::main_window();
                    if !owner.is_null() {
                        crate::dblclick::ask(&format!("panel {}", owner as usize));
                    }
                } else if IsWindowVisible(h) != 0 {
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                0
            }
            WM_NOW => {
                place(h);
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            0x0200 => {
                let Some(n) = now() else { return 0 };
                let mut ev = [24u32, 2, 0, 0, 0, 0]; // TRACKMOUSEEVENT { cbSize, TME_LEAVE, hwnd }
                std::ptr::write_unaligned(ev.as_mut_ptr().add(2) as *mut usize, h as usize);
                TrackMouseEvent(&mut ev);
                CARD.with(|c| {
                    let mut c = c.borrow_mut();
                    let Some(c) = c.as_mut() else { return };
                    let (part, q) = part_at(h, c, &n, x, y);
                    if c.drag.is_some() {
                        let (_, bq) = layout_bar(h, c, &n);
                        let v = bar_value(bq, x);
                        // volume follows the drag (seeking waits for the release)
                        if c.volume && (v * 100.0).round() != (c.drag.unwrap_or(-1.0) * 100.0).round() {
                            send(&format!("vol {}", (v * 100.0).round() as i32));
                        }
                        c.drag = Some(v);
                    } else {
                        c.hover = part;
                    }
                    let _ = q;
                });
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            0x02A3 => {
                // WM_MOUSELEAVE
                CARD.with(|c| if let Some(c) = c.borrow_mut().as_mut() { c.hover = Part::None });
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            0x0201 => {
                let Some(n) = now() else { return 0 };
                CARD.with(|c| {
                    let mut c = c.borrow_mut();
                    let Some(c) = c.as_mut() else { return };
                    let (part, q) = part_at(h, c, &n, x, y);
                    if part == Part::Bar && (c.volume || n.seek) {
                        c.drag = Some(bar_value(q, x));
                        SetCapture(h);
                    }
                });
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            0x0202 => {
                let Some(n) = now() else { return 0 };
                let mut nn = n.clone();
                CARD.with(|c| {
                    let mut c = c.borrow_mut();
                    let Some(c) = c.as_mut() else { return };
                    if let Some(v) = c.drag.take() {
                        ReleaseCapture();
                        if c.volume {
                            send(&format!("vol {}", (v * 100.0).round() as i32));
                            nn.vol = (v * 100.0).round() as i32;
                        } else {
                            let ms = (v * n.dur as f32) as i64;
                            send(&format!("seek {ms}"));
                            nn.pos = ms;
                            nn.at = Some(Instant::now());
                        }
                        return;
                    }
                    match part_at(h, c, &n, x, y).0 {
                        Part::Play => { send("toggle"); nn.playing = !n.playing; nn.pos = n.position(); nn.at = Some(Instant::now()); }
                        Part::Prev => send("prev"),
                        Part::Next => send("next"),
                        Part::Shuffle => { send("shuffle"); nn.shuffle = 1 - n.shuffle; }
                        Part::Repeat => { send("repeat"); nn.repeat = (n.repeat + 1) % 3; }
                        Part::Volume => c.volume = !c.volume,
                        Part::Open => open_app(&n),
                        _ => {}
                    }
                });
                // show the change at once; the helper's next report confirms it
                *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(nn);
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            0x020A => {
                // the wheel changes the app's volume
                let Some(n) = now() else { return 0 };
                if n.vol >= 0 {
                    let step = if (wp >> 16) as i16 > 0 { 5 } else { -5 };
                    let v = (n.vol + step).clamp(0, 100);
                    send(&format!("vol {v}"));
                    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Now { vol: v, ..n });
                    CARD.with(|c| if let Some(c) = c.borrow_mut().as_mut() { c.volume = true });
                    InvalidateRect(h, std::ptr::null(), 0);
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

unsafe fn layout_bar(h: Hwnd, c: &Card, _n: &Now) -> (Part, [i32; 4]) {
    let mut r = [0i32; 4];
    GetClientRect(h, &mut r);
    let q = layout(r[2] * 96 / c.scale, 0).into_iter().find(|p| p.0 == Part::Bar).unwrap().1;
    (Part::Bar, q.map(|v| v * c.scale / 96))
}

/// Brings the playing app's window up, or starts the app again when it has none (closed to the tray).
fn open_app(n: &Now) {
    #[link(name = "user32")]
    extern "system" {
        fn SetForegroundWindow(h: Hwnd) -> i32;
    }
    let win = n.win as Hwnd;
    unsafe {
        if !win.is_null() && IsWindowVisible(win) != 0 {
            ShowWindow(win, if IsIconic(win) != 0 { 9 } else { 5 }); // SW_RESTORE / SW_SHOW
            SetForegroundWindow(win);
        } else {
            send("open");
        }
    }
}

unsafe fn run_window() {
    // wait for Discord's window: the card belongs to it
    while crate::dblclick::main_window().is_null() {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let owner = crate::dblclick::main_window();
    let scale = GetDpiForWindow(owner).max(96) as i32;
    let px = |v: i32| v * scale / 96;
    let face = w("Segoe UI");
    let icons = w("Segoe MDL2 Assets");
    CARD.with(|c| {
        *c.borrow_mut() = Some(Card {
            scale,
            bold: CreateFontW(-px(14), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
            font: CreateFontW(-px(13), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
            small: CreateFontW(-px(12), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
            icons: CreateFontW(-px(16), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, icons.as_ptr()),
            hover: Part::None,
            volume: false,
            drag: None,
            cover: std::ptr::null_mut(),
            cover_key: String::new(),
            themed: false,
        })
    });
    let class = w("PhoxisPlayer");
    register(&class, card_proc, 32649); // hand cursor
    // WS_POPUP; WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE; owned by Discord's window, so it stays just above it
    let h = CreateWindowExW(0x80 | 0x0800_0000, class.as_ptr(), std::ptr::null(), 0x8000_0000, 0, 0, px(300), px(HEIGHT),
                            owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    if h.is_null() {
        return crate::log("MediaPlayer: no window");
    }
    let round: u32 = 2;
    DwmSetWindowAttribute(h, 33, &round as *const u32 as *const c_void, 4);
    WINDOW.store(h as usize, Ordering::SeqCst);
    crate::log("MediaPlayer: card ready");
    SetTimer(h, 1, 250, std::ptr::null());
    SetTimer(h, 2, 800, std::ptr::null());
    crate::dblclick::ask(&format!("panel {}", owner as usize));
    let mut msg: Msg = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
