//! Desktop notifications: a tray icon balloon (Windows shows it as a toast), shown from its own thread so the
//! gateway thread never waits on the shell.
use std::ffi::c_void;

#[repr(C)]
struct NotifyIconData {
    size: u32,
    hwnd: *mut c_void,
    id: u32,
    flags: u32,
    callback_message: u32,
    icon: *mut c_void,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    timeout: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: *mut c_void,
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(msg: u32, data: *mut NotifyIconData) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32,
                       parent: *mut c_void, menu: *mut c_void, inst: *mut c_void, param: *mut c_void) -> *mut c_void;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *const u8;
}

const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_INFO: u32 = 0x10;
const NIIF_USER: u32 = 4;

fn copy<const N: usize>(dst: &mut [u16; N], s: &str) {
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(N - 1)) {
        *d = c;
    }
}

pub fn show(title: &str, text: &str) {
    crate::log(&format!("notify: {title}: {text}"));
    // in Discord, like Vencord's notices; Windows' own balloon below too, for when Discord is minimised
    crate::popup::toast(title, text);
    let (title, text) = (title.to_string(), text.to_string());
    std::thread::spawn(move || unsafe {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, std::ptr::null_mut(),
                                   std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        let mut d: NotifyIconData = std::mem::zeroed();
        d.size = std::mem::size_of::<NotifyIconData>() as u32;
        d.hwnd = hwnd;
        d.id = 0x5048;
        d.flags = NIF_ICON | NIF_TIP | NIF_INFO;
        d.icon = LoadIconW(GetModuleHandleW(std::ptr::null()) as *mut c_void, 1 as *const u16); // the exe's first icon
        if d.icon.is_null() {
            d.icon = LoadIconW(std::ptr::null_mut(), 32516 as *const u16); // IDI_INFORMATION
        }
        d.info_flags = NIIF_USER;
        copy(&mut d.tip, "Phoxis");
        copy(&mut d.info_title, &title);
        copy(&mut d.info, &text);
        if Shell_NotifyIconW(NIM_ADD, &mut d) == 0 {
            crate::log(&format!("notify: tray icon refused (hwnd {hwnd:?}, icon {:?})", d.icon));
        }
        std::thread::sleep(std::time::Duration::from_secs(12));
        Shell_NotifyIconW(NIM_DELETE, &mut d);
        DestroyWindow(hwnd);
    });
}
