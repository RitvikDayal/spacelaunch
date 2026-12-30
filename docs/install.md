# Install SpaceLaunch

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

**On Windows**, download `spacelaunch-setup-x64.exe` from [Releases](https://github.com/RitvikDayal/spacelaunch/releases/latest) and open it. It installs for you only, needs no administrator, and adds SpaceLaunch to the Start menu. It is not signed, so Windows may warn you the first time: "More info", then "Run anyway". The first time, the orb shows you around: it tries your microphone, asks which AI to use and when to ask you, and has you practise in Notepad. Uninstalling keeps your settings, saved keys and the speech model.

Or install it from PowerShell, which also checks the download:

```
irm https://ritvikdayal.github.io/spacelaunch/install.ps1 | iex
```

**Updates**: when a new version is out, the orb says so and offers "Install now", "What's new" and "Later". After "Later" it is still in the orb's right-click menu. With the Windows installer or the line above, "Install now" does everything: it downloads the new version, checks it against its published checksum, installs it and opens the orb again. It does so only when nothing runs or is lined up in the orb, and Esc twice stops the download. Afterwards, AI apps that have SpaceLaunch connected may have to be started again, and hands-free has to be turned on again unless it starts with the orb. Any other copy opens the download page. Versions before 0.14.2 do not look for updates, so install over them once yourself; your settings stay.

**On a Mac** (macOS 14 or newer, Apple silicon): download `spacelaunch-macos-arm64.zip` from the [latest release](https://github.com/RitvikDayal/spacelaunch/releases/latest), unpack it, move SpaceLaunch to Applications and open it. It is not signed by Apple, so macOS stops it the first time: allow it in System Settings, under Privacy & Security. The first run then asks for two things there: **Accessibility**, to press and type for you and to hear Esc, and **Screen & System Audio Recording**, to see the app you use. The microphone is asked for when you first speak. macOS can forget these after an update; turn SpaceLaunch off and on again in both lists then. When an AI app or a terminal starts SpaceLaunch, macOS asks for that app instead.

**On Linux**, or on Windows without installing, download the archive and unpack it. You can check that a download was built here, from this code:

```
gh attestation verify spacelaunch-windows-x64.zip --repo RitvikDayal/spacelaunch
```

**Or build it** with [Rust](https://rustup.rs) 1.89 or newer:

```
cargo install --locked --git https://github.com/RitvikDayal/spacelaunch
```

The tools for an AI app start in about 30 ms and take 3 MB of memory before they use an app (0.6.0 on a Windows 11 laptop, median of 15 starts).

| System | State |
|---|---|
| Windows 11 | Works; see [Tested](tested.md) |
| Linux, X11 | Works through controls only, no clicks by coordinates. Needs `zenity`. The orb opens and takes requests, but needs the AI for each of them |
| Linux, Wayland | Not tested. Build with `--features wayland` |
| macOS 14 or newer, Apple silicon | New. Tried on macOS 27 with Safari, Zen, Finder, TextEdit, Calculator and System Settings, and few others yet. To build the app yourself: `cargo build --release && sh installer/macos.sh` |

## Something does not work

On Windows, after the installer, in PowerShell:

```
& "$env:LOCALAPPDATA\Programs\SpaceLaunch\spacelaunch.exe" doctor
```

On a Mac, in Terminal:

```
/Applications/SpaceLaunch.app/Contents/MacOS/spacelaunch doctor
```

If it is somewhere else, for example because you built it yourself (on a Mac that is `target/macos/SpaceLaunch.app/Contents/MacOS/spacelaunch`), use that path. Version 0.15.0 writes only `spacelaunch` in its hints, such as `spacelaunch settings`: put the same full path there.

It says what is missing and how to fix it: the settings, your AI and whether its key or server answers, the microphone, the speech model and, on a Mac, the permissions. It sends no picture of your screen and asks no AI anything. Whether Claude Code or Codex is signed in, it cannot see: start them once in a terminal.
