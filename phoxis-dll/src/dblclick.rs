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
    if ($p[0] -eq 'gat') {
      # GameActivityToggle's button is the 32px left of the mic button (it has no accessibility node of its own)
      $m = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$p[1]).FindFirst('Descendants', $mute)
      if ($m) {
        $r = $m.Current.BoundingRectangle; $x = [double]$p[2]; $y = [double]$p[3]
        if ($x -ge $r.X - $r.Width -and $x -lt $r.X -and $y -ge $r.Y -and $y -lt $r.Y + $r.Height) { [Console]::Out.WriteLine('gat'); [Console]::Out.Flush() }
      }
      continue
    }
    # only a double-click on a message's text counts (not channels, names, embeds or empty space): the point must be
    # inside a 'message-content-<id>' element, whose parent is the message row 'chat-messages-<channel>-<id>'
    $e = [Windows.Automation.AutomationElement]::FromPoint((New-Object Windows.Point([double]$p[1], [double]$p[2])))
    while ($e -and -not $e.Current.AutomationId.StartsWith('message-content-')) { $e = $walk.GetParent($e) }
    if (-not $e) { continue }
    $row = $walk.GetParent($e)
    $top = if ($row) { $row.Current.BoundingRectangle.Y } else { $e.Current.BoundingRectangle.Y }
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
                            crate::gameactivity::toggle(std::ptr::null_mut(), std::ptr::null_mut());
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

extern "system" fn wndproc(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize {
    if crate::filterbar::key(msg, w) {
        return 0;
    }
    if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONDBLCLK {
        let mut pos = [0i32; 2];
        unsafe { GetCursorPos(&mut pos) };
        if msg == WM_LBUTTONDOWN && crate::enabled("GameActivityToggle") {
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
    unsafe { CallWindowProcW(*PREV.get().unwrap(), hwnd, msg, w, l) }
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
