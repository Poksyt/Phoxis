//! Backup & Restore page actions: import/export settings.json through Windows' file dialogs, open the settings folder.
//! The dialogs run on their own thread so Discord keeps drawing while one is open.
use std::ffi::c_void;

#[repr(C)]
struct OpenFileName {
    size: u32,
    owner: *mut c_void,
    instance: *mut c_void,
    filter: *const u16,
    custom_filter: *mut u16,
    max_custom_filter: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    file_extension: u16,
    def_ext: *const u16,
    cust_data: isize,
    hook: *mut c_void,
    template: *const u16,
    reserved: *mut c_void,
    reserved2: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(o: *mut OpenFileName) -> i32;
    fn GetSaveFileNameW(o: *mut OpenFileName) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn message(text: &str, error: bool) {
    unsafe { MessageBoxW(crate::dblclick::main_window(), w(text).as_ptr(), w("Phoxis").as_ptr(), if error { 0x10 } else { 0x40 }) };
}

/// A path picked in a file dialog; `save` picks a new file.
fn pick(save: bool, title: &str) -> Option<String> {
    let mut file = w("phoxis-settings.json");
    file.resize(1024, 0);
    let filter: Vec<u16> = "Phoxis settings (*.json)\0*.json\0All files\0*.*\0\0".encode_utf16().collect();
    let (title, ext) = (w(title), w("json"));
    let mut o: OpenFileName = unsafe { std::mem::zeroed() };
    o.size = std::mem::size_of::<OpenFileName>() as u32;
    o.owner = crate::dblclick::main_window();
    o.filter = filter.as_ptr();
    o.file = file.as_mut_ptr();
    o.max_file = file.len() as u32;
    o.title = title.as_ptr();
    o.def_ext = ext.as_ptr();
    // OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR, or OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
    o.flags = if save { 0x2 | 0x8 } else { 0x1000 | 0x800 | 0x8 };
    let ok = unsafe { if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) } };
    (ok != 0).then(|| String::from_utf16_lossy(&file[..file.iter().position(|&c| c == 0).unwrap_or(0)]))
}

pub extern "C" fn import(_: *mut c_void, _: *mut c_void) {
    std::thread::spawn(|| {
        let Some(path) = pick(false, "Import Phoxis settings") else { return };
        match std::fs::read_to_string(&path) {
            Ok(text) if crate::import_settings(&text) => message("Settings imported.", false),
            Ok(_) => message("That file is not a Phoxis settings file. Nothing was changed.", true),
            Err(e) => message(&format!("Could not read the file: {e}"), true),
        }
    });
}

pub extern "C" fn export(_: *mut c_void, _: *mut c_void) {
    std::thread::spawn(|| {
        let Some(path) = pick(true, "Export Phoxis settings") else { return };
        match std::fs::write(&path, crate::export_settings()) {
            Ok(()) => message("Settings exported.", false),
            Err(e) => message(&format!("Could not save the file: {e}"), true),
        }
    });
}

pub extern "C" fn open_folder(_: *mut c_void, _: *mut c_void) {
    let _ = std::fs::create_dir_all(crate::home());
    crate::shell_open(&crate::home().to_string_lossy());
}
