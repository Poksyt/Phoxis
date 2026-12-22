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
    crate::opt("classic", "Classic window\nShow the player as a separate window over the panel, as before, instead of inside Discord", Kind::Toggle(false)),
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
    rate: f64,    // playback speed
    updated: i64, // when the app last told Windows its position (unix ms); -1: unknown
    seeked: i64,  // when the helper did the last seek (unix ms)
    at: Option<Instant>,
}

impl Now {
    fn position(&self) -> i64 {
        let gone = if self.playing { self.at.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0 * self.rate) } else { 0.0 };
        (self.pos + gone as i64).min(self.dur.max(0))
    }

    /// Takes over from the last report without the timeline jumping: the apps' positions are a bit off each time, so a
    /// small difference is only moved toward, and never by going back: the timeline waits instead. A report from before a seek (`stale`) doesn't move it.
    fn follow(&mut self, old: &Now, stale: bool) {
        if (&self.title, &self.artist, self.dur) != (&old.title, &old.artist, old.dur) {
            return;
        }
        let (shown, off) = (old.position(), self.pos - old.position());
        if stale {
            self.pos = shown;
        } else if self.playing && old.playing && off.abs() < 1500 {
            self.pos = shown + off.max(0) / 8;
            self.at = Some(Instant::now() + std::time::Duration::from_millis((-off).max(0) as u64 / 8));
        }
    }

    /// Whether this report is from before the seek sent at `seek` (unix ms), at `now`: Windows keeps the old position
    /// until the app updates it, for some apps only every 5 s, and an update in the first second can still be from before
    /// the app did the seek. An app that ignores the seek is believed again after 10 s.
    fn before(&self, seek: i64, now: i64) -> bool {
        now - seek < 1500 || now - seek < 10_000 && self.updated > 0 && (self.seeked < seek || self.updated < self.seeked + 1000)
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
            std::thread::spawn(tick);
        }
    } else {
        stop_helper();
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    repaint();
}

/// Redraws the card each time its shown second changes, while something plays.
fn tick() {
    loop {
        let playing = crate::enabled("MediaPlayer").then(now).flatten().filter(|n| n.playing && n.dur > 0 && n.position() < n.dur);
        let playing_now = playing.is_some();
        let wait = playing.map_or(500.0, |n| (1000 - n.position() % 1000) as f64 / n.rate + 5.0);
        std::thread::sleep(std::time::Duration::from_millis(wait as u64));
        if playing_now && native() {
            crate::dblclick::draw();
        }
    }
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
    if on_top && crate::gameactivity::mute_rect().is_none() {
        crate::dblclick::ask(&format!("rect {}", owner as usize)); // the card's colour is read there (theme.rs)
    }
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
            let mut now = parse(&line);
            // during a volume drag and just after, the volume shown is the one dragged to, not the app's (lagging) report
            let held = VOL_HOLD.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed().as_millis() < 1500);
            if held || DRAG.load(Ordering::Relaxed) == BAR_VOLUME {
                if let (Some(n), Some(old)) = (now.as_mut(), NOW.lock().unwrap_or_else(|e| e.into_inner()).as_ref()) {
                    n.vol = old.vol;
                }
            }
            let stale = now.as_ref().is_some_and(|n| n.before(SEEK_AT.load(Ordering::Relaxed), unix_ms()));
            let changed = {
                let old = NOW.lock().unwrap_or_else(|e| e.into_inner());
                if let (Some(n), Some(old)) = (now.as_mut(), old.as_ref()) {
                    n.follow(old, stale);
                }
                let key = |n: &Option<Now>| n.as_ref().map(|n| (n.title.clone(), n.artist.clone(), n.playing, n.shuffle, n.repeat, n.vol, n.app.clone()));
                key(&old) != key(&now)
            };
            if changed && native() && !crate::dblclick::draw() {
                crate::native::redraw_soft();
            }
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
        rate: raw_field(line, "rate").and_then(|v| v.trim().parse().ok()).filter(|r| *r > 0.0).unwrap_or(1.0),
        updated: num("updated"),
        seeked: num("seeked"),
        at: Some(Instant::now()),
    })
}

#[cfg(test)]
#[test]
fn parses_report() {
    let n = parse(r#"{"src":"system","app":"Brave Browser","title":"T","artist":"A","playing":true,"pos":5,"dur":10,"shuffle":-1,"repeat":-1,"vol":100,"art":"C:\\x","win":5,"seek":1}"#).unwrap();
    assert!(n.playing && n.dur == 10 && n.vol == 100 && n.shuffle == -1 && n.art == "C:\\x" && n.rate == 1.0);
}

#[cfg(test)]
#[test]
fn timeline_follows() {
    let at = |pos: i64, playing: bool| Now { title: "T".into(), playing, pos, dur: 100_000, rate: 1.0, at: Some(Instant::now()), ..Default::default() };
    let after = |old: Now, mut new: Now, stale: bool| { new.follow(&old, stale); new.pos };
    let near = |a: i64, b: i64| (a - b).abs() < 50; // the test's own time
    assert!(near(after(at(10_000, true), at(10_800, true), false), 10_100)); // a bit behind: moved toward
    let mut ahead = at(9_200, true);
    ahead.follow(&at(10_000, true), false);
    assert!(near(ahead.position(), 10_000) && ahead.at.unwrap() > Instant::now()); // a bit ahead: waits, never goes back
    assert!(near(after(at(10_000, true), at(50_000, true), false), 50_000)); // seeked in the app: followed
    assert!(near(after(at(50_000, true), at(10_000, true), true), 50_000)); // seeked here, the app is late: kept
    assert!(near(after(at(10_000, true), at(10_300, false), false), 10_300)); // paused: the app's own place
    assert!(near(after(at(50_000, false), at(10_000, false), true), 50_000)); // the same while paused
    let report = |updated: i64| Now { updated, seeked: 100_050, ..Default::default() };
    assert!(report(99_000).before(100_000, 104_000)); // the app hasn't updated its position since the seek
    assert!(report(100_200).before(100_000, 104_000)); // it did just before doing the seek
    assert!(!report(101_200).before(100_000, 104_000)); // it has
    assert!(Now { seeked: 90_000, ..report(101_200) }.before(100_000, 102_000)); // the helper hasn't done the seek yet
    assert!(!report(99_000).before(100_000, 111_000)); // it never will: believed again
    assert!(report(-1).before(100_000, 101_000) && !report(-1).before(100_000, 102_000)); // Cider doesn't say
    let fast = Now { rate: 2.0, at: Instant::now().checked_sub(std::time::Duration::from_secs(1)), ..at(10_000, true) };
    assert!(near(fast.position(), 12_000));
}

/// When the last seek was sent (unix ms).
static SEEK_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64)
}

fn send(cmd: &str) {
    use std::io::Write;
    if cmd.starts_with("seek ") {
        SEEK_AT.store(unix_ms(), Ordering::Relaxed);
    }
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
    let show = !native()
        && crate::enabled("MediaPlayer")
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

// ---- the card drawn by Discord itself, above the user panel (see lib.rs: page 201) ----

/// Showing the volume control in place of the progress bar.
static VOLUME_MODE: AtomicBool = AtomicBool::new(false);

/// Whether the card is drawn by Discord (the installer found where): then the separate window stays hidden.
pub fn native() -> bool {
    crate::host_child_available() && !crate::classic("MediaPlayer")
}

/// The panel's colour as GPUI's Hsla (for the cards drawn above it).
pub fn panel_hsla() -> [f32; 4] {
    crate::theme::panel_color().map(hsla).unwrap_or([0.0, 0.0, 0.1, 1.0])
}

/// A click on one of the card's buttons (from native::click).
pub fn act(k: u8) {
    let Some(n) = now() else { return };
    let mut nn = n.clone();
    match k {
        0 => send("prev"),
        1 => {
            send("toggle");
            nn.playing = !n.playing;
            nn.pos = n.position();
            nn.at = Some(Instant::now());
        }
        2 => send("next"),
        3 => {
            send("shuffle");
            nn.shuffle = 1 - n.shuffle;
        }
        4 => {
            send("repeat");
            nn.repeat = (n.repeat + 1) % 3;
        }
        5 => open_app(&n),
        6 => {
            VOLUME_MODE.fetch_xor(true, Ordering::Relaxed);
        }
        7 | 8 => {
            let v = if k == 8 { 100 } else { 0 };
            send(&format!("vol {v}"));
            nn.vol = v;
        }
        _ => {}
    }
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(nn);
}

/// The player as an element for the user panel's host, or None when nothing plays (or the plugin is off).
pub fn native_card(ui: &mut crate::Ui) -> Option<crate::Out> {
    use crate::native::{intern, media_icon_button};
    use crate::F;
    if !crate::enabled("MediaPlayer") || !native() {
        return None;
    }
    let n = now()?;
    let set = |ui: &mut crate::Ui, d: crate::Out, f: &dyn Fn(*mut u8)| unsafe { f(ui.style(d)) };
    let card = ui.flex(true, 6.0);
    ui.card(card, 1.0);
    // opaque, in the panel's own colour (it sits over the channel list), as one more card of the panel
    let bg = panel_hsla();
    set(ui, card, &|st| unsafe {
        *(st.add(0x158) as *mut [f32; 4]) = bg;
        // joined to the panel: the card reaches 8px under the panel's own card (drawn after it, so on top), which
        // fills in behind the panel's rounded top corners; the extra bottom padding keeps the controls clear of it
        *(st.add(0x228) as *mut u64) = crate::px(-8.0); // margin-bottom
        *(st.add(0x1a8) as *mut u64) = crate::px(20.0); // padding-bottom
    });

    // cover, title and artist, volume
    let top = ui.flex(false, 10.0);
    set(ui, top, &|st| unsafe { *st.add(0x279) = 4 });
    let art = ui.flex(false, 0.0);
    set(ui, art, &|st| unsafe {
        *(st.add(0x1e8) as *mut u64) = crate::px(40.0);
        *(st.add(0x1f0) as *mut u64) = crate::px(40.0);
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(4.0);
        }
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.25];
        *(st.add(0xf8) as *mut u64) = 1; // flex_shrink: 0
    });
    // the cover, served to Discord's image loader by icons::asset; the grey box stays behind it while it loads
    let art = match crate::icons::cover_path(&n.art, &format!("{}|{}|{}", n.art, n.title, n.artist)) {
        Some(path) => {
            let img = ui.image(path, 40.0, 4.0);
            ui.child_any(art, img)
        }
        None => art,
    };
    let top = ui.map2(F::ChildDiv, top, art);
    let app = if n.app.is_empty() { "your device" } else { n.app.as_str() };
    let by = if n.artist.is_empty() { app.to_string() } else { format!("{} · {app}", clip(&n.artist, 22)) };
    let (t, a) = (ui.text(intern(&clip(&n.title, 28))), ui.text(intern(&by)));
    let col = ui.map2(F::TextCol, t, a);
    set(ui, col, &|st| unsafe {
        *(st.add(0x1e8) as *mut u64) = 3; // width: auto
        *(st.add(0xf0) as *mut u64) = 0x3f80_0000_0000_0001; // flex_grow: 1
    });
    let top = ui.map2(F::ChildDiv, top, col);
    let open = media_icon_button(ui, "phoxis-media-open", crate::icons::OPEN_ICON, 5); // shows the app
    let top = ui.map2(F::ChildButton, top, open);
    let card = ui.map2(F::ChildDiv, card, top);

    // progress (or volume) bar with the time (or percent)
    let volume = VOLUME_MODE.load(Ordering::Relaxed) && n.vol >= 0;
    let drag = DRAG.load(Ordering::Relaxed);
    let preview = f32::from_bits(DRAG_AT.load(Ordering::Relaxed));
    let frac = if drag != 0 {
        preview // the bar follows the mouse while dragged
    } else if volume {
        n.vol as f32 / 100.0
    } else if drag == BAR_SEEK {
        preview
    } else if n.dur > 0 {
        n.position() as f32 / n.dur as f32
    } else {
        0.0
    };
    let mut row = ui.flex(false, 8.0);
    set(ui, row, &|st| unsafe { *st.add(0x279) = 4 });
    // Apple Music's volume: a quiet speaker, the line, a loud speaker (clicks: silent / full)
    if volume {
        let low = media_icon_button(ui, "phoxis-media-vol-low", crate::icons::volume_icon(0), 7);
        row = ui.map2(F::ChildButton, row, low);
    }
    let b = bar(ui, if volume { BAR_VOLUME } else { BAR_SEEK }, frac);
    row = ui.map2(F::ChildDiv, row, b);
    if volume {
        let high = media_icon_button(ui, "phoxis-media-vol-high", crate::icons::volume_icon(100), 8);
        row = ui.map2(F::ChildButton, row, high);
    }
    let shown_pos = if drag == BAR_SEEK { (preview * n.dur as f32) as i64 } else { n.position() };
    // the time keeps a fixed width, so the bar doesn't move as the digits change; the volume line has no number
    if !volume {
        let time = format!("{} / {}", fmt_time(shown_pos), fmt_time(n.dur));
        let t = ui.text(intern(&time));
        let t = ui.map(F::Body, t);
        let holder = ui.flex(false, 0.0);
        set(ui, holder, &|st| unsafe {
            *(st.add(0x1e8) as *mut u64) = crate::px(if n.dur >= 600_000 { 86.0 } else { 70.0 });
            *(st.add(0xf8) as *mut u64) = 1; // flex_shrink: 0
        });
        let holder = ui.map2(F::ChildText, holder, t);
        row = ui.map2(F::ChildDiv, row, holder);
    }
    let card = ui.map2(F::ChildDiv, card, row);

    // controls, and the app's button
    let mut controls = ui.flex(false, 2.0);
    set(ui, controls, &|st| unsafe { *st.add(0x279) = 4 });
    let buttons: [(&'static str, &str, u8, bool); 5] = [
        ("phoxis-media-shuffle", crate::icons::SHUFFLE_ICON, 3, n.shuffle >= 0),
        ("phoxis-media-prev", crate::icons::PREVIOUS_ICON, 0, true),
        ("phoxis-media-play", if n.playing { crate::icons::PAUSE_ICON } else { crate::icons::PLAY_ICON }, 1, true),
        ("phoxis-media-next", crate::icons::NEXT_ICON, 2, true),
        ("phoxis-media-repeat", if n.repeat == 1 { crate::icons::REPEAT_ONE_ICON } else { crate::icons::REPEAT_ICON }, 4, n.repeat >= 0),
    ];
    for (id, icon, k, shown) in buttons {
        if shown {
            let b = media_icon_button(ui, id, icon, k);
            let active = (k == 3 && n.shuffle == 1) || (k == 4 && n.repeat > 0);
            if active {
                unsafe { crate::set_variant(b, 1) }; // variant Secondary: a neutral box (Active is Discord's green)
            }
            controls = ui.map2(F::ChildButton, controls, b);
        }
    }
    if n.vol >= 0 {
        let spacer = ui.flex(false, 0.0);
        set(ui, spacer, &|st| unsafe {
            *(st.add(0x1e8) as *mut u64) = 3;
            *(st.add(0xf0) as *mut u64) = 0x3f80_0000_0000_0001;
        });
        controls = ui.map2(F::ChildDiv, controls, spacer);
        let v = media_icon_button(ui, "phoxis-media-volume", crate::icons::volume_icon(n.vol), 6);
        if VOLUME_MODE.load(Ordering::Relaxed) {
            unsafe { crate::set_variant(v, 1) };
        }
        controls = ui.map2(F::ChildButton, controls, v);
    }
    let card = ui.map2(F::ChildDiv, card, controls);
    Some(ui.map(F::AnyEl, card))
}

/// `s` cut to `n` characters with an ellipsis (the card shows one line each).
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>().trim_end()) }
}

/// A screen colour (0x00BBGGRR) as GPUI's Hsla.
pub fn hsla(c: u32) -> [f32; 4] {
    let (r, g, b) = ((c & 0xff) as f32 / 255.0, (c >> 8 & 0xff) as f32 / 255.0, (c >> 16 & 0xff) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return [0.0, 0.0, l, 1.0];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h6 = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [h6 / 6.0, s, l, 1.0]
}

#[cfg(test)]
#[test]
fn rubber_band() {
    assert_eq!(rubber(0.0), 0.0);
    assert!(rubber(40.0) > 6.9 && rubber(40.0) < 7.1);
    assert!(rubber(-1000.0) > -14.0 && rubber(-1000.0) < -13.0);
}

#[cfg(test)]
#[test]
fn colours_and_clipping() {
    let red = hsla(0x0000_00ff);
    assert!((red[0] - 0.0).abs() < 0.01 && (red[1] - 1.0).abs() < 0.01 && (red[2] - 0.5).abs() < 0.01);
    let blue = hsla(0x00ff_0000);
    let pinkish = hsla(0x0080_80ff); // r 255, g 128, b 128: hue 0
    assert!(pinkish[0].abs() < 0.01);
    let orange = hsla(0x0000_80ff); // r 255, g 128: hue 30 degrees
    assert!((orange[0] - 30.0 / 360.0).abs() < 0.01);
    assert!((blue[0] - 2.0 / 3.0).abs() < 0.01);
    assert_eq!(clip("abcdef", 4), "abc…");
    assert_eq!(clip("abc", 4), "abc");
}

// ---- the card's bars (progress, volume): followed in Discord's window procedure, drawn like iOS's ----
//
// Each bar holds a GPUI canvas whose prepaint closure records the bar's bounds every frame, so a press, drag or
// release in Discord's window can be placed on it. At rest a bar is a thin, dim line; while pressed it grows thicker
// and a little wider with a white fill, animated over ~150 ms (and back on release).

const BAR_SEEK: u8 = 1;
const BAR_VOLUME: u8 = 2;
/// The bar being dragged (0: none).
static DRAG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Where a drag is, 0..1 (f32 bits).
static DRAG_AT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// How pressed each bar looks, 0..1 (f32 bits): animated toward 1 while dragged, 0 otherwise.
static GROW: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];
/// How far each bar is stretched past an edge, in px (f32 bits): negative left, positive right.
static STRETCH: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];

/// The rubber band's stretch for dragging `over` px past an edge: grows ever slower, up to 14px.
fn rubber(over: f32) -> f32 {
    let s = 14.0 * (1.0 - 1.0 / (1.0 + over.abs() / 40.0));
    s.copysign(over)
}

/// The bars' bounds in Discord's window (logical px: x, y, w, h), from their canvases.
static BARS: Mutex<[Option<[f32; 4]>; 2]> = Mutex::new([None, None]);

extern "C" fn seek_bounds(_: *mut u8, b: *const [f32; 4], _w: *mut c_void, _a: *mut c_void) {
    BARS.lock().unwrap_or_else(|e| e.into_inner())[0] = Some(unsafe { *b });
}
extern "C" fn volume_bounds(_: *mut u8, b: *const [f32; 4], _w: *mut c_void, _a: *mut c_void) {
    BARS.lock().unwrap_or_else(|e| e.into_inner())[1] = Some(unsafe { *b });
}
static SEEK_BOUNDS: crate::FnOnceVtable = crate::FnOnceVtable { drop: 0, size: 0, align: 1, call: seek_bounds };
static VOLUME_BOUNDS: crate::FnOnceVtable = crate::FnOnceVtable { drop: 0, size: 0, align: 1, call: volume_bounds };

/// A bar: an invisible hit area holding the line and its fill, sized by how pressed it is (`which`: BAR_*).
fn bar(ui: &mut crate::Ui, which: u8, frac: f32) -> crate::Out {
    use crate::F;
    let g = f32::from_bits(GROW[(which - 1) as usize].load(Ordering::Relaxed));
    let set = |ui: &mut crate::Ui, d: crate::Out, f: &dyn Fn(*mut u8)| unsafe { f(ui.style(d)) };
    let outer = ui.flex(false, 0.0);
    set(ui, outer, &|st| unsafe {
        *(st.add(0x1e8) as *mut u64) = 3; // width: auto, growing
        *(st.add(0xf0) as *mut u64) = 0x3f80_0000_0000_0001;
        *(st.add(0x1f0) as *mut u64) = crate::px(16.0);
        *st.add(0x279) = 4; // align_items: Center
    });
    let h = 4.0 + 6.0 * g; // 4px at rest, 10px pressed
    let track = ui.flex(false, 0.0);
    set(ui, track, &|st| unsafe {
        *(st.add(0x1e8) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        *(st.add(0x1f0) as *mut u64) = crate::px(h);
        // stretched when dragged past the right end (iOS's rubber band); the left end stays put
        let stretch = f32::from_bits(STRETCH[(which - 1) as usize].load(Ordering::Relaxed));
        *(st.add(0x220) as *mut u64) = crate::px(-stretch.max(0.0)); // margin-right: stretched past the right end
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(h / 2.0);
        }
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.5, 0.3 + 0.1 * g];
    });
    let fill = ui.flex(false, 0.0);
    set(ui, fill, &|st| unsafe {
        *(st.add(0x1e8) as *mut u64) = (frac.clamp(0.0, 1.0).to_bits() as u64) << 32 | 2;
        *(st.add(0x1f0) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        for k in 0..4 {
            *(st.add(0x130 + 8 * k) as *mut u64) = crate::px(h / 2.0);
        }
        let bg = st.add(0x150);
        std::ptr::write_bytes(bg, 0, 0x48);
        *(bg.add(8) as *mut [f32; 4]) = [0.0, 0.0, 0.78 + 0.22 * g, 0.75 + 0.25 * g];
    });
    let track = ui.map2(F::ChildDiv, track, fill);
    let outer = ui.map2(F::ChildDiv, outer, track);
    let c = ui.canvas(if which == BAR_SEEK { &SEEK_BOUNDS } else { &VOLUME_BOUNDS });
    let outer = ui.child_any(outer, c);
    // an invisible button over it: the hand cursor, and a hover Discord redraws on (native::redraw relies on that)
    let cover = ui.flex(false, 0.0);
    set(ui, cover, &|st| unsafe {
        *st.add(0x275) = 1; // position: Absolute
        for k in 0..4 {
            *(st.add(0x1c8 + 8 * k) as *mut u64) = crate::px(0.0);
        }
        for o in [0x1e8, 0x1f0] {
            *(st.add(o) as *mut u64) = (1f32.to_bits() as u64) << 32 | 2;
        }
        *st.add(0x270) = 2; // overflow: Hidden (the spaces would run past it)
        *st.add(0x271) = 2;
        *(st.add(0x100) as *mut u64) = 1; // opacity: Some(0.0)
    });
    let id = if which == BAR_SEEK { "phoxis-media-seekbar" } else { "phoxis-media-volbar" };
    // a label of spaces makes the button as wide as the bar; opacity 0 hides it (and its hover box) but keeps the hits
    let b = crate::native::media_button(ui, id, crate::SPACES, 99);
    unsafe { crate::set_variant(b, 9) }; // variant ColorMix: transparent
    let cover = ui.map2(F::ChildButton, cover, b);
    ui.map2(F::ChildDiv, outer, cover)
}

/// Redraws Discord by nudging its idea of the mouse on and off bar `k`'s hit area (wherever the real mouse is).
fn redraw_bar(k: usize) {
    #[link(name = "user32")]
    extern "system" {
        fn ClientToScreen(h: Hwnd, p: *mut [i32; 2]) -> i32;
    }
    let owner = crate::dblclick::main_window();
    let Some(r) = BARS.lock().unwrap_or_else(|e| e.into_inner())[k] else { return crate::native::redraw() };
    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    // on: the bar's middle; off: just past its right end (beside it, so a held button drags over nothing else)
    let mut on = [((r[0] + r[2] / 2.0) * scale) as i32, ((r[1] + r[3] / 2.0) * scale) as i32];
    let mut off = [((r[0] + r[2] + 4.0) * scale) as i32, on[1]];
    unsafe {
        ClientToScreen(owner, &mut on);
        ClientToScreen(owner, &mut off);
    }
    crate::filterbar::poke_between(on, off);
}

/// Whether a bar is being dragged (the cursor stays the hand meanwhile).
pub fn dragging() -> bool {
    DRAG.load(Ordering::Relaxed) != 0
}

/// Animates bar `k`'s pressed look toward `to` (0 or 1) over ~150 ms, redrawing each step.
fn animate(k: usize, to: f32) {
    static GEN: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];
    let gen = GEN[k].fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        for _ in 0..10 {
            if GEN[k].load(Ordering::Relaxed) != gen {
                return; // a newer animation took over
            }
            let g = f32::from_bits(GROW[k].load(Ordering::Relaxed));
            let next = if to > g { (g + 0.15).min(to) } else { (g - 0.15).max(to) };
            GROW[k].store(next.to_bits(), Ordering::Relaxed);
            let st = f32::from_bits(STRETCH[k].load(Ordering::Relaxed));
            let st = if to == 0.0 { st * 0.5 } else { st }; // released: spring back
            STRETCH[k].store((if st.abs() < 0.3 { 0.0 } else { st }).to_bits(), Ordering::Relaxed);
            redraw_bar(k);
            if next == to && (to != 0.0 || st.abs() < 0.3) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });
}

/// When a volume drag ended: the app's volume reports are ignored for 1.5 s after it.
static VOL_HOLD: Mutex<Option<Instant>> = Mutex::new(None);

/// Ends a drag where it is: a seek goes to the place shown.
fn release() {
    let drag = DRAG.swap(0, Ordering::Relaxed);
    if drag == 0 {
        return;
    }
    animate((drag - 1) as usize, 0.0);
    if drag == BAR_VOLUME {
        if let Some(n) = now() {
            let v = (f32::from_bits(DRAG_AT.load(Ordering::Relaxed)) * 100.0).round() as i32;
            send(&format!("vol {v}"));
            *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Now { vol: v, ..n });
            // the app's reports lag behind: keep showing this volume for a moment
            *VOL_HOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }
    if drag == BAR_SEEK {
        if let Some(n) = now() {
            let ms = (f32::from_bits(DRAG_AT.load(Ordering::Relaxed)) * n.dur as f32) as i64;
            send(&format!("seek {ms}"));
            *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Now { pos: ms, at: Some(Instant::now()), ..n });
        }
    }
    redraw_bar((drag - 1) as usize);
}

/// While a drag lasts: a button released outside Discord's window never reaches it, so the button is watched and the
/// drag ends when it is up.
fn watch_release() {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(k: i32) -> i16;
    }
    std::thread::spawn(|| {
        while DRAG.load(Ordering::Relaxed) != 0 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if unsafe { GetAsyncKeyState(1) } >= 0 {
                // VK_LBUTTON up (the high bit is clear); Discord's own button-up may have done this already
                release();
            }
        }
    });
}

/// Discord's mouse messages (0x200 move, 0x201 down, 0x202 up): pressing and dragging the bars. Never swallows them.
pub fn mouse(msg: u32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(p: *mut [i32; 2]) -> i32;
        fn ScreenToClient(h: Hwnd, p: *mut [i32; 2]) -> i32;
    }
    let owner = crate::dblclick::main_window();
    let mut p = [0i32; 2];
    if owner.is_null() || unsafe { GetCursorPos(&mut p) } == 0 || unsafe { ScreenToClient(owner, &mut p) } == 0 {
        return;
    }
    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    let (x, y) = (p[0] as f32 / scale, p[1] as f32 / scale);
    let shown = if VOLUME_MODE.load(Ordering::Relaxed) { BAR_VOLUME } else { BAR_SEEK };
    let Some(r) = BARS.lock().unwrap_or_else(|e| e.into_inner())[(shown - 1) as usize] else { return };
    let inside = x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
    let at = ((x - r[0]) / r[2].max(1.0)).clamp(0.0, 1.0);
    let drag = DRAG.load(Ordering::Relaxed);
    match msg {
        0x0201 if inside && drag == 0 => {
            DRAG.store(shown, Ordering::Relaxed);
            animate((shown - 1) as usize, 1.0);
            watch_release();
        }
        0x0202 if drag != 0 => return release(),
        _ => {}
    }
    let dragging = DRAG.load(Ordering::Relaxed);
    if dragging == 0 {
        return;
    }
    let over = if x > r[0] + r[2] { x - r[0] - r[2] } else { 0.0 };
    STRETCH[(dragging - 1) as usize].store(rubber(over).to_bits(), Ordering::Relaxed);
    let old = f32::from_bits(DRAG_AT.swap(at.to_bits(), Ordering::Relaxed));
    if (old - at).abs() > 0.003 || msg == 0x0201 || over != 0.0 {
        if dragging == BAR_VOLUME {
            // the app follows along (the line itself shows the drag, not the app's reports)
            static SENT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
            let v = (at * 100.0).round() as i32;
            if SENT.swap(v, Ordering::Relaxed) != v {
                send(&format!("vol {v}"));
            }
        }
        redraw_bar((dragging - 1) as usize);
    }
}

// ---- the cursor while dragging a bar ----
//
// The redraws above nudge Discord's idea of the mouse on and off the bar, and Discord sets the cursor to match each
// time: the cursor would flicker between the hand and the arrow. While a bar is dragged, Discord's SetCursor calls
// (its import entry is pointed at `set_cursor`) all get the hand.

static REAL_SET_CURSOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

extern "system" fn set_cursor(c: *mut c_void) -> *mut c_void {
    #[link(name = "user32")]
    extern "system" {
        fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
    }
    let real: extern "system" fn(*mut c_void) -> *mut c_void =
        unsafe { std::mem::transmute(REAL_SET_CURSOR.load(Ordering::Relaxed)) };
    if DRAG.load(Ordering::Relaxed) != 0 || crate::native::dragging() {
        return real(unsafe { LoadCursorW(std::ptr::null_mut(), 32649 as *const u16) }); // IDC_HAND
    }
    real(c)
}

/// Points Discord's import of user32!SetCursor at `set_cursor`.
pub fn hook_cursor() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(n: *const u16) -> *mut c_void;
        fn GetProcAddress(m: *mut c_void, n: *const u8) -> usize;
    }
    unsafe {
        let user32 = GetModuleHandleW(w("user32.dll").as_ptr());
        let real = GetProcAddress(user32, b"SetCursor\0".as_ptr());
        let Some((rdata, len)) = crate::section(b".rdata\0\0") else { return };
        if real == 0 {
            return;
        }
        // the import address table holds the real address: find it in .rdata
        for at in (rdata..rdata + len - 8).step_by(8) {
            if *(at as *const usize) == real {
                REAL_SET_CURSOR.store(real, Ordering::Relaxed);
                crate::write_mem(at, &(set_cursor as extern "system" fn(*mut c_void) -> *mut c_void as usize).to_le_bytes());
                return;
            }
        }
        crate::log("MediaPlayer: Discord's SetCursor import not found; the cursor may flicker while dragging");
    }
}
