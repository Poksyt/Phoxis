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

#[cfg(test)]
mod tests {
    use super::*;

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
