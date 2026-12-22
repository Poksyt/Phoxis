//! DoubleClickToReply (MessageTweaks): double-clicking a message replies to it, or edits it if it is your own.
//! Phoenix exposes its UI through UI Automation, and the hovered message's toolbar has a Reply button ("Vastaa" in
//! Finnish). We watch Discord's main window for double-clicks; a hidden PowerShell helper, started once, looks up the
//! Reply button nearest the click and invokes it. The window procedure itself only queues a line for the helper.
use std::ffi::c_void;
use std::io::Write;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(cb: extern "system" fn(*mut c_void, isize) -> i32, param: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    fn GetWindow(hwnd: *mut c_void, cmd: u32) -> *mut c_void;
    fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
    fn CallWindowProcW(prev: isize, hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize;
    fn GetDoubleClickTime() -> u32;
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn GetMessageTime() -> i32;
    fn GetWindowRect(hwnd: *mut c_void, r: *mut [i32; 4]) -> i32;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> i32;
    fn SetWindowsHookExW(id: i32, f: extern "system" fn(i32, usize, isize) -> isize, m: *mut c_void, thread: u32) -> *mut c_void;
    fn CallNextHookEx(h: *mut c_void, code: i32, w: usize, l: isize) -> isize;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const u16, m: *mut *mut c_void) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn SetCursor(c: *mut c_void) -> *mut c_void;
    fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
}

const GWLP_WNDPROC: i32 = -4;
const WM_LBUTTONDOWN: u32 = 0x201;
const WM_LBUTTONDBLCLK: u32 = 0x203;

static PREV: OnceLock<isize> = OnceLock::new();
static MAIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Discord's main window, once found (null before).
pub fn main_window() -> *mut c_void {
    MAIN.load(std::sync::atomic::Ordering::Relaxed) as *mut c_void
}

/// The number Discord puts in its own messages to this window (it ignores them without it), read from its frame ones.
static FRAME_KEY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// A redraw asked for here that Discord hasn't got to yet.
static DRAWING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const DRAW: u32 = 0x404; // GPUI's "force update": draws the window now

/// Has Discord draw its window again. Unlike the posted mouse moves of filterbar::poke this isn't input: it doesn't
/// count as you being active, and nothing under the mouse changes. False when that isn't possible (yet).
pub fn draw() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(h: *mut c_void) -> i32;
    }
    let (key, main) = (FRAME_KEY.load(Relaxed), main_window());
    if key == 0 || main.is_null() {
        return false;
    }
    if unsafe { IsIconic(main) } == 0 && !DRAWING.swap(true, Relaxed) && unsafe { PostMessageW(main, DRAW, key, 0) } == 0 {
        DRAWING.store(false, Relaxed);
    }
    true
}
static LAST: Mutex<(i32, [i32; 2])> = Mutex::new((0, [0, 0]));

const HELPER: &str = r#"
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
$walk = [Windows.Automation.TreeWalker]::ControlViewWalker
$names = @('Reply','Vastaa') + ($env:PHOXIS_REPLY -split ',' | Where-Object { $_ })
$edits = @('Edit','Muokkaa') + ($env:PHOXIS_EDIT_LABEL -split ',' | Where-Object { $_ })
$button = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button)
$mute = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::AutomationIdProperty,'user-panel-mute')
while (($line = [Console]::In.ReadLine()) -ne $null) {
  try {
    $p = $line.Split(' ')
    if ($p[0] -eq 'rect') {
      # where the mic button is, for GameActivityToggle's button left of it
      $m = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$p[1]).FindFirst('Descendants', $mute)
      if ($m) { $r = $m.Current.BoundingRectangle; [Console]::Out.WriteLine("rect $([int]$r.X) $([int]$r.Y) $([int]$r.Width) $([int]$r.Height)"); [Console]::Out.Flush() }
      continue
    }
    if ($p[0] -eq 'nameat') {
      # the Settings sidebar item at a point (to tell a click on "Plugins")
      $e = [Windows.Automation.AutomationElement]::FromPoint((New-Object Windows.Point([double]$p[1], [double]$p[2])))
      for ($i = 0; $e -and $i -lt 4; $i++) { if ($e.Current.Name -eq 'Plugins') { [Console]::Out.WriteLine('nameat Plugins'); [Console]::Out.Flush(); break }; $e = $walk.GetParent($e) }
      continue
    }
    if ($p[0] -eq 'panel') {
      # MediaPlayer's card goes above the user panel: where its account, settings and mute buttons are, and whether
      # the panel is what is at the mute button (not covered by settings or a popup)
      $w = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$p[1])
      $ids = 'user-panel-account','user-panel-settings','user-panel-mute' | ForEach-Object {
        $w.FindFirst('Descendants', (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::AutomationIdProperty, $_))) }
      if ($ids.Count -eq 3 -and $ids[0] -and $ids[1] -and $ids[2]) {
        $a = $ids[0].Current.BoundingRectangle; $s = $ids[1].Current.BoundingRectangle; $m = $ids[2].Current.BoundingRectangle
        $e = [Windows.Automation.AutomationElement]::FromPoint((New-Object Windows.Point(($m.X + $m.Width / 2), ($m.Y + $m.Height / 2))))
        $vis = 0
        for ($i = 0; $e -and $i -lt 6; $i++) { if ($e.Current.AutomationId -like 'user-panel*') { $vis = 1; break }; $e = $walk.GetParent($e) }
        # Settings covers the panel without changing what UI Automation finds there
        if ($w.FindFirst('Descendants', (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::AutomationIdProperty, 'user-settings-close')))) { $vis = 0 }
        [Console]::Out.WriteLine("panel $([int]$a.X) $([int]$a.Y) $([int]$a.Width) $([int]$a.Height) $([int]$s.X) $([int]$s.Y) $([int]$s.Width) $([int]$s.Height) $([int]$m.Y) $vis"); [Console]::Out.Flush()
      } else { [Console]::Out.WriteLine('panel 0 0 0 0 0 0 0 0 0 0'); [Console]::Out.Flush() } # no panel (Settings is open)
      continue
    }
    if ($p[0] -eq 'gat') {
      # GameActivityToggle's button is 32px wide, 8px left of the mic button (it has no accessibility node of its own)
      $m = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$p[1]).FindFirst('Descendants', $mute)
      if ($m) {
        $r = $m.Current.BoundingRectangle; $x = [double]$p[2] + $r.Width / 4; $y = [double]$p[3]
        if ($x -ge $r.X - $r.Width -and $x -lt $r.X -and $y -ge $r.Y -and $y -lt $r.Y + $r.Height) { [Console]::Out.WriteLine('gat'); [Console]::Out.Flush() }
      }
      continue
    }
    # only a double-click on a message counts (its text, embeds or images; not channels or anything else): the point
    # must be inside a message row 'chat-messages-<channel>-<id>' (image-only messages have no 'message-content-<id>')
    $e = [Windows.Automation.AutomationElement]::FromPoint((New-Object Windows.Point([double]$p[1], [double]$p[2])))
    while ($e -and -not $e.Current.AutomationId.StartsWith('chat-messages-')) { $e = $walk.GetParent($e) }
    if (-not $e) { continue }
    $top = $e.Current.BoundingRectangle.Y
    $w = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$p[0])
    $all = $w.FindAll('Descendants', $button)
    # the hovered message's toolbar floats just above its row. Your own messages only expose Edit there, so with
    # editOwn off fall back to Reply of the same toolbar if any.
    $want = if ($p[3] -eq '1') { $names + $edits } else { $names }
    $r = $all | Where-Object { ($want -contains $_.Current.Name) -and [math]::Abs($_.Current.BoundingRectangle.Y - $top) -le 48 } |
      Sort-Object { [math]::Abs($_.Current.BoundingRectangle.Y - $top) }, { if ($edits -contains $_.Current.Name) { 0 } else { 1 } } | Select-Object -First 1
    if ($r) { $r.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
  } catch {}
}
"#;

/// Sends one command line to the UI Automation helper.
pub fn ask(line: &str) {
    let _ = helper().lock().map(|h| h.send(line.to_string()));
}

fn helper() -> &'static Mutex<Sender<String>> {
    static H: OnceLock<Mutex<Sender<String>>> = OnceLock::new();
    H.get_or_init(|| {
        let (tx, rx) = channel::<String>();
        std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            let child = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", HELPER])
                .env("PHOXIS_REPLY", crate::option("DoubleClickToReply.label").unwrap_or_default())
                .env("PHOXIS_EDIT_LABEL", crate::option("DoubleClickToReply.editLabel").unwrap_or_default())
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .creation_flags(0x0800_0000)
                .spawn();
            let Ok(mut child) = child else { return };
            let mut stdin = child.stdin.take().unwrap();
            if let Some(out) = child.stdout.take() {
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                        if line == "gat" {
                            // Discord's own code must run on its UI thread: let the window procedure do it
                            unsafe { PostMessageW(main_window(), crate::gameactivity::WM_TOGGLE, 0, 0) };
                        } else if line == "nameat Plugins" {
                            crate::native::back_to_list();
                        } else if let Some(r) = line.strip_prefix("panel ") {
                            let v: Vec<i32> = r.split(' ').filter_map(|x| x.parse().ok()).collect();
                            if let [ax, ay, aw, ah, sx, sy, sw, sh, my, vis] = v[..] {
                                crate::popup::player::set_panel([ax, ay, aw, ah], [sx, sy, sw, sh], my, vis == 1);
                            }
                        } else if let Some(r) = line.strip_prefix("rect ") {
                            let v: Vec<i32> = r.split(' ').filter_map(|x| x.parse().ok()).collect();
                            if let [x, y, w, h] = v[..] {
                                crate::gameactivity::set_mute_rect([x, y, w, h]);
                            }
                        }
                    }
                });
            }
            for line in rx {
                if writeln!(stdin, "{line}").is_err() {
                    break;
                }
            }
        });
        Mutex::new(tx)
    })
}

/// Whether a bar (MediaPlayer's or a settings slider) is being dragged.
pub fn dragging() -> bool {
    crate::popup::player::dragging() || crate::native::dragging()
}

extern "system" fn wndproc(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        0x40b..=0x40d => FRAME_KEY.store(w, std::sync::atomic::Ordering::Relaxed), // Discord's frame messages
        DRAW => DRAWING.store(false, std::sync::atomic::Ordering::Relaxed),
        _ => {}
    }
    if msg == 0x0200 {
        if w & crate::filterbar::POKE != 0 {
            // Phoxis's own redraw nudge: straight to Discord, without the marker
            return unsafe { CallWindowProcW(*PREV.get().unwrap(), hwnd, msg, w & !crate::filterbar::POKE, l) };
        }
        if dragging() {
            // the real mouse while a bar is dragged: the bar follows it, Discord doesn't see it (else it hovers what is
            // under the pointer and switches the cursor and hover looks back and forth)
            crate::popup::player::mouse(msg);
            crate::native::mouse(msg);
            return 0;
        }
    }
    // Discord's message loop acts on some keys (Escape, Ctrl+letters) before they reach this procedure: a hook on its
    // UI thread sees every message as it is taken from the queue. Installed from here, the UI thread: a hook goes
    // away with the thread that set it.
    static HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !HOOKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let mut module = std::ptr::null_mut();
        // the hook procedure is in phoxis.dll: Windows wants that module's handle
        unsafe { GetModuleHandleExW(6, get_message as *const u16, &mut module) }; // FROM_ADDRESS | UNCHANGED_REFCOUNT
        if unsafe { SetWindowsHookExW(3, get_message, module, GetCurrentThreadId()) }.is_null() { // WH_GETMESSAGE
            crate::log("keyboard hook: not installed; Phoxis text fields won't get Escape or Ctrl keys");
        }
    }
    // keyboard messages reach the text fields through `get_message`; clicks still come this way
    let keys = (0x0100..=0x0109).contains(&msg);
    if !keys && (crate::native::key(msg, w) || crate::filterbar::key(msg, w)) {
        return 0;
    }
    if msg == crate::gameactivity::WM_TOGGLE {
        crate::gameactivity::toggle(std::ptr::null_mut(), std::ptr::null_mut());
        return 0;
    }
    if matches!(msg, 0x0200 | 0x0201 | 0x0202) {
        crate::popup::player::mouse(msg);
        crate::native::mouse(msg);
    }
    if msg == 0x0202 && crate::native::OPEN.load(std::sync::atomic::Ordering::Relaxed) != usize::MAX {
        // a plugin's settings are showing: a click on "Plugins" in the sidebar goes back to the list
        let mut p = [0i32; 2];
        unsafe { GetCursorPos(&mut p) };
        ask(&format!("nameat {} {}", p[0], p[1]));
    }
    if msg == 0x02A3 {
        crate::gameactivity::left(); // WM_MOUSELEAVE
    }
    if matches!(msg, 0x0200 | 0x0201 | 0x0202) && crate::gameactivity::on_mouse(hwnd, msg) {
        crate::gameactivity::toggle(std::ptr::null_mut(), std::ptr::null_mut());
    }
    if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONDBLCLK {
        let mut pos = [0i32; 2];
        unsafe { GetCursorPos(&mut pos) };
        if msg == WM_LBUTTONDOWN && crate::enabled("GameActivityToggle") && !crate::gameactivity::knows_place() {
            // the user panel is in the window's bottom left corner; only clicks there can hit the button
            let mut r = [0i32; 4];
            if unsafe { GetWindowRect(hwnd, &mut r) } != 0 && pos[1] > r[3] - 160 && pos[0] < r[0] + 700 {
                let _ = helper().lock().map(|h| h.send(format!("gat {} {} {}", hwnd as isize, pos[0], pos[1])));
            }
        }
        let now = unsafe { GetMessageTime() };
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let quick = now.wrapping_sub(last.0) as u32 <= unsafe { GetDoubleClickTime() };
        let near = (pos[0] - last.1[0]).abs() <= 4 && (pos[1] - last.1[1]).abs() <= 4;
        if (msg == WM_LBUTTONDBLCLK || (quick && near)) && crate::enabled("DoubleClickToReply") {
            let edit = crate::option("DoubleClickToReply.editOwn").map_or(true, |v| v == "1") as u8;
            let _ = helper().lock().map(|h| h.send(format!("{} {} {} {edit}", hwnd as isize, pos[0], pos[1])));
            *last = (0, [i32::MIN, i32::MIN]); // a third click starts over
        } else {
            *last = (now, pos);
        }
    }
    if msg == 0x0020 && dragging() {
        // WM_SETCURSOR: Windows would put the arrow back between Discord's own cursor updates
        unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), 32649 as *const u16)) }; // IDC_HAND
        return 1;
    }
    let r = unsafe { CallWindowProcW(*PREV.get().unwrap(), hwnd, msg, w, l) };
    if matches!(msg, 0x0200 | 0x0020) {
        crate::gameactivity::cursor(); // WM_MOUSEMOVE, WM_SETCURSOR
    }
    r
}

/// WH_GETMESSAGE: each message Discord's UI thread takes off its queue, before Discord sees it. While a Phoxis text
/// field (or the plugin search) is typed into, its keys go there, and Discord gets WM_NULL in their place.
extern "system" fn get_message(code: i32, remove: usize, m: isize) -> isize {
    #[repr(C)]
    struct Msg {
        hwnd: *mut c_void,
        message: u32,
        w: usize,
        l: isize,
    }
    if code >= 0 && remove == 1 && m != 0 {
        let msg = unsafe { &mut *(m as *mut Msg) };
        if (0x0100..=0x0109).contains(&msg.message) && (crate::native::key(msg.message, msg.w) || crate::filterbar::key(msg.message, msg.w)) {
            msg.message = 0; // WM_NULL: handled
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, remove, m) }
}

extern "system" fn find(hwnd: *mut c_void, out: isize) -> i32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        // the main window: visible, ours, no owner
        if pid == std::process::id() && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, 4).is_null() {
            *(out as *mut *mut c_void) = hwnd;
            return 0;
        }
    }
    1
}

/// Waits for Discord's main window, then subclasses it (once).
pub fn start() {
    std::thread::spawn(|| loop {
        let mut hwnd: *mut c_void = std::ptr::null_mut();
        unsafe { EnumWindows(find, &mut hwnd as *mut _ as isize) };
        if !hwnd.is_null() {
            MAIN.store(hwnd as usize, std::sync::atomic::Ordering::Relaxed);
            // store the old procedure first: wndproc may run as soon as it is swapped in
            let _ = PREV.set(unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) });
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wndproc as *const () as isize) };
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
}
