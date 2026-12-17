# Phoxis

A client mod for Discord's new desktop app (Phoenix).

## Install

1. Download `Phoxis Installer.exe` from [Releases](https://github.com/Poksyt/Phoxis/releases).
2. Run it, pick your Discord install and press **Install**.

Discord overwrites the patched files whenever it updates, so press **Install** again after that.

**Reinstall / Repair** downloads everything again and re-applies it. You'll want it after opening the emoji picker for the first time, and again after you pick a new skin tone.

**Uninstall** puts the original files back.

## Plugins (Some plugins are still in dev)

Every plugin starts off. You can switch them on and off inside Discord, under **Settings → Phoxis → Plugins**. Search by name, or show only the enabled or disabled ones. A plugin with options has a cog next to its switch, and that opens a settings popup in whatever theme Discord is using. Some plugins need a Discord restart, and Phoxis offers to do that for you.

Your settings are saved in `%APPDATA%\Phoxis\settings.json`. **Settings → Phoxis → Backup & Restore** can export them to a file and import them again.

- **EmojiReplace** swaps Twemoji for Apple emoji in messages, the message box and the emoji picker (up to Emoji 17 / iOS 26.4). Restart Discord after toggling it.
- **SilentTyping** stops other people from seeing "is typing..." when you type.
- **CustomIdle** sets you to Idle once you've gone a number of minutes without input. You choose the number, and 0 means never. Phoenix itself only marks you away for notifications.
- **IgnoreActivities** hides activities from your status, either by type (Playing, Streaming, Listening, Watching, Competing) or by name. Your custom status is never hidden.
- **DoubleClickToReply** does what it says. Double-click a message's text and you're replying to it. Double-click your own message and you can edit it instead, if you turn that on.
- **MessageLogger** keeps deleted messages and shows them as red text. If someone edits a message, the earlier text sits below it in gray. It only works on messages that arrived while Discord was open. You can leave out your own messages or bots, and clear the log.
- **RelationshipNotifier** tells you when a friend removes you, a friend request goes away, or you get removed from a server or group DM. It also catches the ones that happened while Discord was closed.
- **TypingTweaks** names who is typing even when it's more than three people.
- **VcNarrator** has Windows speech say who joins, leaves or moves in your voice channel, and when you mute or deafen. You can pick any voice installed on your PC and choose what it announces.
- **MediaPlayer** shows what's playing above your user panel: the cover, title, artist, a progress bar you can drag, previous / play / next, shuffle, repeat, the app's volume and a button that opens the app. It works with Cider, Spotify and anything else Windows sees playing. Cider asks once to let Phoxis in, and Phoxis remembers the answer.
- **GameActivityToggle** puts a game controller button next to your mic. Click it to turn Discord's "Share my activity" setting on or off, and it stays in sync if you flip that setting yourself. It can only change Discord's setting after you've opened **Settings → Activity Privacy** once since starting Discord. Before that, it just hides the game from your status.
- **FakeNitro** sends emoji and stickers you can't use as image links, shows those links as the real thing, and unlocks every Go Live quality.
- **NoTrack** blocks Discord's analytics, metrics and Sentry crash reports.
- **AlwaysTrust** opens links and files without the "untrusted domain" and "suspicious file" popups.
- **DisableCallIdle** stops Discord from kicking you out of a DM call after 3 minutes alone, or moving you to the AFK channel.
- **VolumeBooster** lets user and stream volume go past 200%. At 2x the slider goes up to 400%.
- **CustomRPC** puts a custom activity on your profile. You can set the type, name, details, state, image and elapsed time. Other people only see it if activity sharing is turned on in Activity Privacy.

## Building

```powershell
pip install pillow numpy zstandard capstone pyinstaller
cargo build --release --manifest-path phoxis-dll/Cargo.toml
Copy-Item phoxis-dll/target/release/phoxis.dll phoxis/phoxis.dll
python installer.py
pyinstaller --onefile --windowed --name "Phoxis Installer" --hidden-import phoxis.plugins.emoji_replace --hidden-import phoxis.plugins.settings_section --add-data "phoxis/phoxis.dll;phoxis" --collect-binaries capstone installer.py
```

## Credits

- Emoji images are from [iamcal/emoji-data](https://github.com/iamcal/emoji-data). Apple emoji © Apple Inc. Twemoji © X Corp, CC-BY 4.0.
- Phoxis was inspired by [Vencord](https://github.com/Vendicated/Vencord) and DevilBro's EmojiReplace theme.

## Disclaimer

Discord is a trademark of Discord Inc. I use the name here only to say what Phoxis works with, and that doesn't mean Phoxis is affiliated with or endorsed by Discord Inc.

Modifying the Discord client is against Discord's Terms of Service. Use Phoxis at your own risk.