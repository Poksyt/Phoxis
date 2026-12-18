//! VcNarrator (after Vencord's vcNarrator): speaks voice-channel joins, leaves, moves and your own mute/deafen with
//! Windows' built-in speech. Message templates use {{USER}}, {{DISPLAY_NAME}}, {{NICKNAME}}, {{CHANNEL}}.
use std::collections::HashMap;
use std::sync::Mutex;

use crate::json;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Join,
    Leave,
    Move,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Join => "joinMessage",
            Kind::Leave => "leaveMessage",
            Kind::Move => "moveMessage",
            Kind::Mute => "muteMessage",
            Kind::Unmute => "unmuteMessage",
            Kind::Deafen => "deafenMessage",
            Kind::Undeafen => "undeafenMessage",
        }
    }
    /// Its on/off switch: mute and unmute share one, as do deafen and undeafen.
    fn switch(self) -> &'static str {
        match self {
            Kind::Join => "announceJoins",
            Kind::Leave => "announceLeaves",
            Kind::Move => "announceMoves",
            Kind::Mute | Kind::Unmute => "announceMutes",
            Kind::Deafen | Kind::Undeafen => "announceDeafens",
        }
    }
    fn default(self) -> &'static str {
        match self {
            Kind::Join => "{{USER}} joined",
            Kind::Leave => "{{USER}} left",
            Kind::Move => "{{USER}} moved to {{CHANNEL}}",
            Kind::Mute => "{{USER}} muted",
            Kind::Unmute => "{{USER}} unmuted",
            Kind::Deafen => "{{USER}} deafened",
            Kind::Undeafen => "{{USER}} undeafened",
        }
    }
}

/// The template for `k`: unset means the default, an emptied field means say nothing.
fn template(k: Kind) -> String {
    crate::option(&format!("VcNarrator.{}", k.key())).unwrap_or_else(|| k.default().to_string())
}

fn latin_char(c: char) -> bool {
    matches!(c, '\u{20}'..='\u{7e}' | '\u{a0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' | '\u{2000}'..='\u{206f}')
        || !c.is_alphabetic() && (c.is_numeric() || c.is_whitespace())
}

/// Strips emoji, symbols and (with `latin_only`) other scripts out of a name, so the voice doesn't spell them.
/// shortcut: no Unicode normalization (Vencord uses NFKC), only fullwidth Latin is folded; upgrade if fancy fonts matter.
pub fn clean(s: &str, latin_only: bool) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if ('\u{ff01}'..='\u{ff5e}').contains(&c) { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c };
        let keep = if latin_only {
            latin_char(c)
        } else {
            c.is_alphanumeric() || c.is_whitespace() || c.is_ascii_punctuation() || ('\u{2000}'..='\u{206f}').contains(&c)
        };
        if keep && !c.is_control() {
            if c == '_' && out.ends_with('_') {
                continue;
            }
            out.push(c);
        }
    }
    out.trim().to_string()
}

pub struct Who<'a> {
    pub user: &'a str,
    pub display: &'a str,
    pub nick: &'a str,
    pub channel: &'a str,
}

/// Fills a template in one pass (so a name containing "{{CHANNEL}}" stays as typed). An input that is
/// non-empty but cleans to nothing becomes "Someone"; an empty channel becomes "channel".
pub fn format(tpl: &str, w: &Who, latin_only: bool) -> String {
    let name = |s: &str| {
        let c = clean(s, latin_only);
        if c.is_empty() && !s.is_empty() { "Someone".to_string() } else { c }
    };
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        match &after[..j] {
            "USER" => out.push_str(&name(w.user)),
            "DISPLAY_NAME" => out.push_str(&name(w.display)),
            "NICKNAME" => out.push_str(&name(if w.nick.is_empty() { w.display } else { w.nick })),
            "CHANNEL" => {
                let c = clean(w.channel, latin_only);
                out.push_str(if c.is_empty() { "channel" } else { &c });
            }
            _ => out.push_str(&rest[i..i + 2 + j + 2]),
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Live events only: the "Play example" buttons speak even when their announcement is switched off.
fn announce(k: Kind, w: &Who) {
    if crate::option(&format!("VcNarrator.{}", k.switch())).as_deref() != Some("0") {
        say(k, w);
    }
}

fn say(k: Kind, w: &Who) {
    let tpl = template(k);
    if tpl.is_empty() {
        return;
    }
    let latin = crate::option("VcNarrator.latinOnly").as_deref() == Some("1");
    let text = format(&tpl, w, latin);
    if !text.is_empty() {
        speak(&text);
    }
}

/// Windows' speech voices as (shown name, name), "Windows default" first; read once. Windows.Media.SpeechSynthesis
/// lists the OneCore (Narrator) voices too, which System.Speech doesn't see.
pub fn voices() -> &'static [(&'static str, &'static str)] {
    static V: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                   "$null = [Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media.SpeechSynthesis, ContentType = WindowsRuntime]; \
                    [Windows.Media.SpeechSynthesis.SpeechSynthesizer]::AllVoices | ForEach-Object { $_.DisplayName + '|' + $_.Language }"])
            .creation_flags(0x0800_0000)
            .output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        std::iter::once(("Windows default", ""))
            .chain(text.lines().filter_map(|l| l.trim().split_once('|')).map(|(name, lang)| {
                (leak(format!("{name} ({lang})")), leak(name.to_string()))
            }))
            .collect()
    })
}

/// Says text with Windows' speech (Windows.Media.SpeechSynthesis, so OneCore voices work) through PowerShell, without
/// waiting for it. Everything (text, voice, volume, speed) goes in environment variables, never in the command line,
/// so names can't inject commands.
pub fn speak(text: &str) {
    use std::os::windows::process::CommandExt;
    let num = |key: &str, default: f32| crate::option(&format!("VcNarrator.{key}")).and_then(|v| v.parse::<f32>().ok()).unwrap_or(default);
    let script = "Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
        $asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1; \
        $null = [Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media.SpeechSynthesis, ContentType = WindowsRuntime]; \
        $null = [Windows.Storage.Streams.IInputStream, Windows.Storage.Streams, ContentType = WindowsRuntime]; \
        $s = New-Object Windows.Media.SpeechSynthesis.SpeechSynthesizer; $v = $env:PHOXIS_VOICE; \
        if ($v) { $m = [Windows.Media.SpeechSynthesis.SpeechSynthesizer]::AllVoices | Where-Object { $_.DisplayName -eq $v -or $v -like \"$($_.DisplayName)*\" } | Select-Object -First 1; if ($m) { $s.Voice = $m } } \
        $s.Options.AudioVolume = [double]$env:PHOXIS_VOLUME; $s.Options.SpeakingRate = [double]$env:PHOXIS_RATE; \
        $t = $asTask.MakeGenericMethod([Windows.Media.SpeechSynthesis.SpeechSynthesisStream]).Invoke($null, @($s.SynthesizeTextToStreamAsync($env:PHOXIS_TTS))); $null = $t.Wait(-1); \
        $in = [System.IO.WindowsRuntimeStreamExtensions].GetMethod('AsStreamForRead', [Type[]]@([Windows.Storage.Streams.IInputStream])).Invoke($null, @($t.Result)); \
        $ms = New-Object IO.MemoryStream; $in.CopyTo($ms); $ms.Position = 0; (New-Object System.Media.SoundPlayer $ms).PlaySync()";
    let _ = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("PHOXIS_TTS", text)
        .env("PHOXIS_VOICE", crate::option("VcNarrator.voice").unwrap_or_default())
        .env("PHOXIS_VOLUME", num("volume", 1.0).clamp(0.0, 1.0).to_string())
        .env("PHOXIS_RATE", num("rate", 1.0).clamp(0.5, 6.0).to_string())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
}

// ---- state from gateway events ----

#[derive(Default)]
struct State {
    channels: HashMap<String, (String, i64)>, // channel id -> (name, type)
    mine: Option<(bool, bool)>,               // your own (muted, deafened) while in a voice channel
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static S: std::sync::OnceLock<Mutex<State>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Remembers a server's channel names (from its INITIAL_GUILD / GUILD_CREATE data).
pub fn on_guild(g: &str) {
    let props = json::object(g, "properties").unwrap_or(g);
    let mut s = state();
    for key in ["channels", "threads"] {
        for src in [g, props] {
            for c in json::array_objects(src, key) {
                if let (Some(id), Some(n)) = (json::str_field(c, "id"), json::str_field(c, "name")) {
                    let t = json::raw_field(c, "type").and_then(|t| t.parse().ok()).unwrap_or(2);
                    s.channels.insert(id, (n, t));
                }
            }
        }
    }
}

/// A VOICE_STATE_UPDATE. `before`/`channel` are the user's voice channel ids before and after; `mine` is your own
/// channel (before the update, if the update is yours); `fallback` the name gateway.rs knows them by.
pub fn on_voice(j: &str, user: &str, me: &str, before: Option<&str>, channel: Option<&str>, mine: Option<&str>, fallback: Option<&str>) {
    let is_me = !me.is_empty() && user == me;
    let (name_of, mut s) = (|id: Option<&str>, s: &State| id.and_then(|i| s.channels.get(i)).cloned(), state());
    if is_me {
        // mute/deafen: only while staying in the same channel; joining just records where you start
        let now = (
            json::raw_field(j, "self_mute").as_deref() == Some("true") || json::raw_field(j, "mute").as_deref() == Some("true"),
            json::raw_field(j, "self_deaf").as_deref() == Some("true") || json::raw_field(j, "deaf").as_deref() == Some("true"),
        );
        let prev = s.mine;
        s.mine = channel.map(|_| now);
        if let (Some(prev), Some(_), true) = (prev, channel, before == channel) {
            let kind = if prev.1 != now.1 {
                Some(if now.1 { Kind::Deafen } else { Kind::Undeafen })
            } else if prev.0 != now.0 {
                Some(if now.0 { Kind::Mute } else { Kind::Unmute })
            } else {
                None
            };
            if let Some(k) = kind {
                let (c, _) = name_of(channel, &s).unwrap_or_default();
                drop(s);
                let w = who(j, fallback, is_me, &c);
                announce(k, &Who { user: &w.0, display: &w.1, nick: &w.2, channel: &c });
                return;
            }
        }
    }
    let relevant = is_me || (mine.is_some() && (channel == mine || before == mine));
    if !relevant || before == channel {
        return;
    }
    if mine.and_then(|m| s.channels.get(m)).map_or(false, |c| c.1 == 13) {
        return; // stage channels: too many people
    }
    let kind = match (before, channel) {
        (None, Some(_)) => Kind::Join,
        (Some(_), None) => Kind::Leave,
        _ => Kind::Move,
    };
    let (c, _) = name_of(if kind == Kind::Leave { before } else { channel }, &s).unwrap_or_default();
    drop(s);
    let w = who(j, fallback, is_me, &c);
    announce(kind, &Who { user: &w.0, display: &w.1, nick: &w.2, channel: &c });
}

/// (username, display name, nickname); your own is blank unless sayOwnName is on.
fn who(j: &str, fallback: Option<&str>, is_me: bool, _channel: &str) -> (String, String, String) {
    if is_me && crate::option("VcNarrator.sayOwnName").as_deref() != Some("1") {
        return Default::default();
    }
    let member = json::object(j, "member");
    let user = member.and_then(|m| json::object(m, "user"));
    let username = user.and_then(|u| json::str_field(u, "username")).or_else(|| fallback.map(String::from)).unwrap_or_default();
    let display = user.and_then(|u| json::str_field(u, "global_name")).or_else(|| fallback.map(String::from)).unwrap_or_else(|| username.clone());
    let nick = member.and_then(|m| json::str_field(m, "nick")).unwrap_or_else(|| display.clone());
    (username, display, nick)
}

// ---- "Play example" buttons ----

fn example(k: Kind) {
    say(k, &Who { user: "Phoxis", display: "Phoxis Display", nick: "Phoxis Nick", channel: "General" });
}
pub fn example_join() { example(Kind::Join) }
pub fn example_leave() { example(Kind::Leave) }
pub fn example_move() { example(Kind::Move) }
pub fn example_mute() { example(Kind::Mute) }
pub fn example_unmute() { example(Kind::Unmute) }
pub fn example_deafen() { example(Kind::Deafen) }
pub fn example_undeafen() { example(Kind::Undeafen) }

#[cfg(test)]
mod tests {
    use super::*;

    fn w<'a>(user: &'a str, channel: &'a str) -> Who<'a> {
        Who { user, display: "Disp", nick: "", channel }
    }

    #[test]
    fn templates() {
        assert_eq!(format("{{USER}} moved to {{CHANNEL}}", &w("bob", "General"), false), "bob moved to General");
        assert_eq!(format("{{DISPLAY_NAME}}/{{NICKNAME}}", &w("bob", "x"), false), "Disp/Disp"); // no nick: display name
        assert_eq!(format("{{USER}} left", &w("", "x"), false), "left"); // own name off
        assert_eq!(format("{{USER}} joined", &w("😀", "x"), false), "Someone joined");
        assert_eq!(format("in {{CHANNEL}}", &w("a", "🔊"), false), "in channel");
        assert_eq!(format("{{WHAT}} {{USER", &w("a", "b"), false), "{{WHAT}} {{USER");
        // a name that looks like a placeholder is not expanded again
        assert_eq!(format("{{USER}} {{CHANNEL}}", &w("{{CHANNEL}}", "ch"), false), "{{CHANNEL}} ch");
    }

    #[test]
    fn latin_only() {
        assert_eq!(clean("Игорь_bob", true), "_bob");
        assert_eq!(clean("Игорь_bob", false), "Игорь_bob");
        assert_eq!(clean("José 😀 ＡＢ", true), "José  AB");
        assert_eq!(clean("a___b", false), "a_b");
        assert_eq!(clean("東京 Tokyo 1", true), "Tokyo 1");
    }

}
