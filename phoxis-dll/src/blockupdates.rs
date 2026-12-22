//! BlockUpdates: Discord's updater takes its feed from `new_update_endpoint` in launcher_settings.toml (next to the
//! install's phoenix-* folders), read at start. Pointed at a closed local port, every update check fails: no update
//! arrow, nothing downloaded or installed on restart. Turning it off (or uninstalling Phoxis) takes the line out again.

const KEY: &str = "new_update_endpoint";
const LINE: &str = "new_update_endpoint = \"https://127.0.0.1:1/\"";

fn path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.parent()?.join("launcher_settings.toml"))
}

/// The settings text with our line (and only that feed) when `on`, without it when off.
fn with_line(old: &str, on: bool) -> String {
    let mut lines: Vec<&str> = old.lines().filter(|l| if on { !l.trim_start().starts_with(KEY) } else { l.trim() != LINE }).collect();
    if on {
        lines.push(LINE);
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

pub fn apply(on: bool) {
    let Some(p) = path() else { return };
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let new = with_line(&old, on);
    if new.trim() != old.trim() && std::fs::write(&p, new).is_err() {
        crate::log("BlockUpdates: couldn't write launcher_settings.toml");
    }
}

// ---- keeping a working Discord: Discord's updater installs a new build next to this one (phoenix-<version>) and
// points install-state/phoenix.toml (`next = "<version>"`) at it, so the next start runs it, without Phoxis if Phoxis
// can't patch it yet. While that build isn't patched, phoenix.toml is pointed back here; installing Phoxis on the new
// build (the installer patches the newest one) moves it on. Watched with a folder change notification, no timer. ----

/// `text` with its `next = "..."` set to `version`.
fn with_next(text: &str, version: &str) -> String {
    let line = format!("next = \"{version}\"");
    let mut found = false;
    let mut out: Vec<String> = text.lines().map(|l| {
        if l.trim_start().starts_with("next") && l.contains('=') {
            found = true;
            line.clone()
        } else {
            l.to_string()
        }
    }).collect();
    if !found {
        out.push(line);
    }
    out.join("\n") + "\n"
}

fn next_of(text: &str) -> Option<String> {
    let l = text.lines().find(|l| l.trim_start().starts_with("next") && l.contains('='))?;
    Some(l.split_once('=')?.1.trim().trim_matches('"').to_string())
}

/// Whether the Discord.exe at `exe` has Phoxis in it (the installer adds a `.phoxis` section).
fn patched(exe: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = vec![0u8; 0x1000];
    std::fs::File::open(exe).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head.windows(7).any(|w| w == b".phoxis")
}

/// Points Discord back at this build if it was about to start an update Phoxis doesn't patch yet.
fn hold_check() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (Some(dir), Some(root)) = (exe.parent(), exe.parent().and_then(|p| p.parent())) else { return };
    let Some(here) = dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("phoenix-")) else { return };
    let state = root.join("install-state").join("phoenix.toml");
    let Ok(text) = std::fs::read_to_string(&state) else { return };
    let Some(next) = next_of(&text) else { return };
    let new = root.join(format!("phoenix-{next}")).join("Discord.exe");
    if next == here || !new.exists() || patched(&new) {
        return;
    }
    if std::fs::write(&state, with_next(&text, here)).is_ok() {
        crate::log(&format!("updates: held Discord {next} back; Phoxis doesn't support it yet"));
        crate::native::notice("Discord update held back", &format!("Discord {next} isn't supported by Phoxis yet, so you stay on {here}. Update Phoxis to move on."));
    }
}

/// Watches install-state for Discord's updater (on its own thread).
pub fn hold() {
    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstChangeNotificationW(path: *const u16, subtree: i32, filter: u32) -> isize;
        fn FindNextChangeNotification(h: isize) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
    }
    std::thread::spawn(|| {
        hold_check();
        let Some(dir) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("install-state"))) else { return };
        let path: Vec<u16> = dir.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        let h = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, 0x10 | 0x1) }; // LAST_WRITE | FILE_NAME
        if h == -1 {
            return;
        }
        while unsafe { WaitForSingleObject(h, u32::MAX) } == 0 {
            std::thread::sleep(std::time::Duration::from_millis(300)); // let the updater finish writing
            hold_check();
            if unsafe { FindNextChangeNotification(h) } == 0 {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_version() {
        assert_eq!(next_of("next = \"2.0.101989\"\n").as_deref(), Some("2.0.101989"));
        assert_eq!(with_next("next = \"2.0.101989\"\n", "2.0.101652"), "next = \"2.0.101652\"\n");
        assert_eq!(with_next("other = 1\n", "2.0.1"), "other = 1\nnext = \"2.0.1\"\n");
    }

    #[test]
    fn line() {
        let on = with_line("distribution = \"phoenix\"\n", true);
        assert_eq!(on, format!("distribution = \"phoenix\"\n{LINE}\n"));
        assert_eq!(with_line(&on, true), on);
        assert_eq!(with_line(&on, false), "distribution = \"phoenix\"\n");
        // someone else's feed stays when off
        assert_eq!(with_line("new_update_endpoint = \"https://x/\"\n", false), "new_update_endpoint = \"https://x/\"\n");
    }
}
