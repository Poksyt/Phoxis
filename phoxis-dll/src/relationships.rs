//! RelationshipNotifier's offline check: every READY we remember your friends, servers and group DMs in
//! %APPDATA%\Phoxis\relationships.json; at the next READY, anything that is gone is reported (it happened while Discord
//! was closed, or while the gateway was down). While running, gateway.rs feeds live changes through `live_*` so the file
//! stays current and the same removal isn't reported twice. READY text is only parsed in memory, never logged.
use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::json;

type Map = BTreeMap<String, String>; // id -> name

/// One category is None when READY didn't carry it: then it is neither compared nor overwritten.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Snapshot {
    friends: Option<Map>,
    guilds: Option<Map>,
    groups: Option<Map>,
}

fn name_of(u: &str) -> Option<String> {
    json::str_field(u, "global_name").filter(|n| !n.is_empty()).or_else(|| json::str_field(u, "username"))
}

pub fn parse(j: &str) -> Snapshot {
    let users: Map = json::array_objects(j, "users")
        .into_iter()
        .filter_map(|u| Some((json::str_field(u, "id")?, name_of(u)?)))
        .collect();
    let user_name = |id: &str| users.get(id).cloned().unwrap_or_else(|| format!("User {id}"));
    let has = |k: &str| json::field_span(j, k).is_some();
    let mut s = Snapshot::default();
    if has("relationships") {
        s.friends = Some(json::array_objects(j, "relationships").into_iter()
            .filter(|r| json::raw_field(r, "type").as_deref() == Some("1"))
            .filter_map(|r| {
                let id = json::str_field(r, "id").or_else(|| json::str_field(r, "user_id"))?;
                let name = json::object(r, "user").and_then(name_of).unwrap_or_else(|| user_name(&id));
                Some((id, name))
            }).collect());
    }
    if has("guilds") {
        s.guilds = Some(json::array_objects(j, "guilds").into_iter()
            .filter_map(|g| {
                let id = json::str_field(g, "id")?;
                let name = json::object(g, "properties").and_then(|p| json::str_field(p, "name")).or_else(|| json::str_field(g, "name"));
                Some((id.clone(), name.unwrap_or_else(|| format!("Server {id}")))) // unavailable servers have no name
            }).collect());
    }
    if has("private_channels") {
        s.groups = Some(json::array_objects(j, "private_channels").into_iter()
            .filter(|c| json::raw_field(c, "type").as_deref() == Some("3"))
            .filter_map(|c| {
                let id = json::str_field(c, "id")?;
                Some((id, group_name(c, &users)))
            }).collect());
    }
    s
}

/// The group's name, or its members' names like Discord shows it.
fn group_name(c: &str, users: &Map) -> String {
    json::str_field(c, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let mut names: Vec<String> = json::array_objects(c, "recipients").into_iter().filter_map(name_of).collect();
        if names.is_empty() {
            names = json::field_array_strings(c, "recipient_ids").iter().filter_map(|i| users.get(i).cloned()).collect();
        }
        if names.is_empty() { "a group DM".into() } else { names.join(", ") }
    })
}

/// (kind, name) of everything in `old` that `new` lacks.
pub fn removed(old: &Snapshot, new: &Snapshot) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    for (kind, o, n) in [("friend", &old.friends, &new.friends), ("server", &old.guilds, &new.guilds), ("group", &old.groups, &new.groups)] {
        if let (Some(o), Some(n)) = (o, n) {
            // an empty list where we had entries is far more likely a partial READY than everything gone at once
            if n.is_empty() && !o.is_empty() {
                continue;
            }
            out.extend(o.iter().filter(|(id, _)| !n.contains_key(*id)).map(|(_, name)| (kind, name.clone())));
        }
    }
    out
}

/// `new` over `old`: categories READY didn't carry keep their old content, servers it didn't name their old name.
fn merged(old: &Snapshot, mut new: Snapshot) -> Snapshot {
    if let (Some(o), Some(n)) = (&old.guilds, &mut new.guilds) {
        for (id, name) in n.iter_mut().filter(|(id, name)| **name == format!("Server {id}")) {
            if let Some(known) = o.get(id) {
                *name = known.clone();
            }
        }
    }
    Snapshot {
        friends: new.friends.or_else(|| old.friends.clone()),
        guilds: new.guilds.or_else(|| old.guilds.clone()),
        groups: new.groups.or_else(|| old.groups.clone()),
    }
}

// ---- the file ----

fn path() -> std::path::PathBuf {
    crate::home().join("relationships.json")
}

fn to_text(s: &Snapshot) -> String {
    let cat = |m: &Option<Map>| m.as_ref().map(|m| {
        format!("[{}]", m.iter().map(|(id, n)| format!("{{\"id\":{},\"name\":{}}}", json::quote(id), json::quote(n))).collect::<Vec<_>>().join(","))
    });
    let body: Vec<String> = [("friends", &s.friends), ("guilds", &s.guilds), ("groups", &s.groups)].iter()
        .filter_map(|(k, m)| cat(m).map(|v| format!("\"{k}\":{v}"))).collect();
    format!("{{{}}}", body.join(","))
}

fn from_text(t: &str) -> Snapshot {
    let cat = |k: &str| json::field_span(t, k).is_some().then(|| {
        json::array_objects(t, k).into_iter().filter_map(|o| Some((json::str_field(o, "id")?, json::str_field(o, "name")?))).collect::<Map>()
    });
    Snapshot { friends: cat("friends"), guilds: cat("guilds"), groups: cat("groups") }
}

static CURRENT: Mutex<Option<Snapshot>> = Mutex::new(None);

fn current() -> std::sync::MutexGuard<'static, Option<Snapshot>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner())
}

fn save(s: &Snapshot) {
    let _ = std::fs::create_dir_all(crate::home());
    if std::fs::write(path(), to_text(s)).is_err() {
        crate::log("relationships: could not save relationships.json");
    }
}

/// Reports `gone`, at most a few one by one so a big loss doesn't flood the screen.
fn notify_removed(gone: &[(&'static str, String)]) {
    for (kind, name) in gone.iter().take(5) {
        let (title, text) = match *kind {
            "friend" => ("Friend removed", format!("{name} is no longer on your friends list.")),
            "server" => ("Server removed", format!("You are no longer in {name}.")),
            _ => ("Group DM removed", format!("You are no longer in the group {name}.")),
        };
        crate::notify::show(title, &text);
    }
    if gone.len() > 5 {
        crate::notify::show("Removed", &format!("... and {} more.", gone.len() - 5));
    }
}

/// A READY: compare with what we remembered, report removals, remember the new state.
pub fn on_ready(j: &str) {
    if !crate::enabled("RelationshipNotifier") {
        return;
    }
    let mut new = parse(j);
    // Phoenix's READY lists only some servers; the rest arrive as INITIAL_GUILD events, before or just after it
    if let Some(g) = &mut new.guilds {
        for (id, name) in crate::gateway::known_guilds() {
            g.insert(id, name);
        }
    }
    let count = |m: &Option<Map>| m.as_ref().map_or("none".to_string(), |m| m.len().to_string());
    crate::log(&format!("relationships: READY has friends {}, servers {}, group DMs {}", count(&new.friends), count(&new.guilds), count(&new.groups)));
    let old = std::fs::read_to_string(path()).map(|t| from_text(&t)).unwrap_or_default();
    let gone = removed(&old, &new);
    crate::log(&format!("relationships: {} removed while away", gone.len()));
    // Phoenix's READY lists only some servers; the rest arrive as INITIAL_GUILD events just after it (gateway.rs adds
    // them back through live_guild). So servers missing from READY are reported only if still missing a little later.
    let missing: Vec<(String, String)> = match (&old.guilds, &new.guilds) {
        (Some(o), Some(n)) => o.iter().filter(|(id, _)| !n.contains_key(*id)).map(|(id, name)| (id.clone(), name.clone())).collect(),
        _ => vec![],
    };
    notify_removed(&gone.into_iter().filter(|(kind, _)| *kind != "server").collect::<Vec<_>>());
    let new = merged(&old, new);
    save(&new);
    *current() = Some(new);
    if !missing.is_empty() {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let still: Vec<(&'static str, String)> = {
                let cur = current();
                let known = cur.as_ref().and_then(|s| s.guilds.as_ref());
                let seen = crate::gateway::known_guilds();
                missing.into_iter()
                    .filter(|(id, _)| known.map_or(false, |g| !g.contains_key(id)) && !seen.iter().any(|(s, _)| s == id))
                    .map(|(_, name)| ("server", name)).collect()
            };
            crate::log(&format!("relationships: {} servers still missing after READY", still.len()));
            notify_removed(&still);
        });
    }
}

// ---- live changes, from gateway.rs ----

fn live(f: impl FnOnce(&mut Snapshot)) {
    if let Some(s) = current().as_mut() {
        f(s);
        save(s);
    }
}

pub fn live_friend(id: &str, name: Option<String>, add: bool) {
    live(|s| if let Some(m) = &mut s.friends {
        if add { m.insert(id.into(), name.unwrap_or_else(|| format!("User {id}"))); } else { m.remove(id); }
    });
}

pub fn live_guild(id: &str, name: Option<String>, add: bool) {
    live(|s| if let Some(m) = &mut s.guilds {
        if add { m.insert(id.into(), name.unwrap_or_else(|| format!("Server {id}"))); } else { m.remove(id); }
    });
}

/// Adds the group (from a CHANNEL_CREATE) or removes it; returns its remembered name when removing.
pub fn live_group(id: &str, name: &str, add: bool) -> Option<String> {
    let mut known = None;
    live(|s| if let Some(m) = &mut s.groups {
        if add { m.insert(id.into(), name.into()); } else { known = m.remove(id); }
    });
    known
}

pub fn group_title(c: &str) -> String {
    group_name(c, &Map::new())
}

// ---- the READY hook ----

/// Called by the installer's stub with each READY's JSON (the "d" object) before Discord applies it.
extern "C" fn observe(json: *const u8, len: usize) {
    if json.is_null() || len < 2 || len >= (1 << 30) {
        return;
    }
    let text = unsafe { std::slice::from_raw_parts(json, len) };
    // a panic must not unwind into Discord's code
    let _ = std::panic::catch_unwind(|| {
        let Ok(text) = std::str::from_utf8(text) else { return };
        let text = text.trim_start();
        if text.starts_with('{') {
            crate::gateway::on_ready(json::object(text, "d").unwrap_or(text));
        }
    });
}

/// Fills the stub's slot (an 8-byte function pointer in the .phoxis section) with `observe`.
pub fn install(slot: usize) {
    unsafe { crate::write_mem(slot, &(observe as extern "C" fn(*const u8, usize) as usize).to_le_bytes()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: &str = r#"{"user":{"id":"1"},"users":[{"id":"2","username":"anna","global_name":"Anna"},{"id":"3","username":"bob"}],
        "relationships":[{"id":"2","type":1},{"id":"3","type":1},{"id":"4","type":3,"user":{"id":"4","username":"x"}}],
        "guilds":[{"id":"10","properties":{"name":"Testaus"}},{"id":"11","unavailable":true}],
        "private_channels":[{"id":"20","type":1},{"id":"21","type":3,"name":"","recipients":[{"id":"2","username":"anna"},{"id":"3","username":"bob"}]}]}"#;

    #[test]
    fn parses_ready() {
        let s = parse(READY);
        assert_eq!(s.friends.unwrap().into_iter().collect::<Vec<_>>(), vec![("2".into(), "Anna".into()), ("3".into(), "bob".into())]);
        assert_eq!(s.guilds.unwrap()["11"], "Server 11");
        assert_eq!(s.groups.unwrap()["21"], "anna, bob");
    }

    #[test]
    fn finds_removals_and_survives_missing_categories() {
        let old = parse(READY);
        let new = parse(r#"{"relationships":[{"id":"2","type":1}],"guilds":[{"id":"10","properties":{"name":"Testaus"}}]}"#);
        let mut gone = removed(&old, &new);
        gone.sort();
        assert_eq!(gone, vec![("friend", "bob".to_string()), ("server", "Server 11".to_string())]); // groups not in `new`: untouched
        assert!(removed(&old, &parse(r#"{"relationships":[],"guilds":[]}"#)).is_empty()); // empty looks like a partial READY
        assert_eq!(merged(&old, new).groups, old.groups);
        let nameless = parse(r#"{"guilds":[{"id":"10","data_mode":"partial"}]}"#);
        assert_eq!(merged(&old, nameless).guilds.unwrap()["10"], "Testaus");
    }

    #[test]
    fn file_round_trip() {
        let s = parse(READY);
        assert_eq!(from_text(&to_text(&s)), s);
        assert_eq!(from_text("{}"), Snapshot::default());
    }
}
