# Phoxis

A client mod for Discord's new desktop app (Phoenix).

## Install

1. Download `Phoxis Installer.exe` from [Releases](https://github.com/Poksyt/Phoxis/releases).
2. Run it, pick your Discord install and press **Install**.

Discord overwrites the patched files whenever it updates, so press **Install** again after that.

**Reinstall / Repair** downloads everything again and re-applies it. You'll want it after opening the emoji picker for the first time, and again after you pick a new skin tone.

**Uninstall** puts the original files back.

## Plugins (Some plugins are still in dev)

You can switch plugins on and off inside Discord, under **Settings → Phoxis → Plugins**. A plugin with options has an **Edit** button, and that opens a settings popup in whatever theme Discord is using.

- **EmojiReplace** swaps Twemoji for Apple emoji in messages, the message box and the emoji picker (up to Emoji 17 / iOS 26.4). Restart Discord after toggling it.
- **SilentTyping** stops other people from seeing "is typing..." when you type.
- **CustomIdle** sets you to Idle once you've gone a number of minutes without input. You choose the number, and 0 means never. Phoenix itself only marks you away for notifications.
- **IgnoreActivities** hides activities from your status, either by type (Playing, Streaming, Listening, Watching, Competing) or by name. Your custom status is never hidden.
- **DoubleClickToReply** does what it says. Double-click a message and you're replying to it.
- **MessageLogger** keeps messages that other people delete and shows them as red text. If someone edits a message, the earlier text sits below it in gray. It only works on messages that arrived while Discord was open.
- **RelationshipNotifier** sends a Windows notification if a friend removes you, a friend request goes away, or you get removed from a server.
- **TypingTweaks** names who is typing even when it's more than three people.
- **VcNarrator** has Windows speech say who joins and leaves your voice channel.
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