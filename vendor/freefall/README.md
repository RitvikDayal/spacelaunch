# Freefall's Rust crates

From https://github.com/walidboulanouar/freefall at 9c4912dd4ae3ff9a6736c58af90fafb826fee931 (MIT, see the NOTICE file in the repo root), with these open pull requests applied:

- #1668 by Kyzcreig: Windows Background: type into classic edit controls without taking the foreground
- #1980 by Sraccity: Linux: type #N into an element without EditableText is refused, not reported as typed
- #2036 by boboluya: fix(linux): replace selected text when typing into an AT-SPI field
- #2287 by fraco-oxza: fix(linux): press Chromium and Electron elements by their doDefault action
- #2548 by Theskr142: Stop reusing stale Windows frames after capture failures
- #2584 by claudeYang-codex: Windows: disable automatic UIA focus before Background actions
- #2597 by E55BOMB: Linux: list AT-SPI switches and document roles
- #2606 by fraco-oxza: fix(linux): press Chromium check boxes and radio buttons by check or uncheck
- #2768 by Theskr142: Rust clients: Esc twice during a screenshot or control read sends nothing of it
- #2773 by Theskr142: Windows Private mode: keep working while a menu, list or dialog is open
- #2792 by Theskr142: Windows: a button that opens a dialog no longer holds Freefall up
- #2828 by Theskr142: Windows: the control list says whether a switch is on
- #2845 by Theskr142: Windows Background: clicks and scrolls by position work in Settings and other newer apps
- #2863 by Theskr142: Windows Background: a scroll in Edge or Chrome goes as far as asked, not twice
- #2941 by Paraschauhan0511: safety(client-core): keep password focus tracking across refused, failed, and non-focusing element actions
- #2943 by Paraschauhan0511: privacy(linux-x11): read _NET_WM_NAME before WM_NAME and align managed window fallback

#2584 is applied in part, #2768 without its test, and #2606, #2792 and #2845 were merged by hand. The crates' own tests are left out.

Changed here:

- Windows and Linux: pointer moves and button or key releases are no longer queued. While an app was shared but idle they piled up in memory.
- Windows: the graphics device and the answer to `GraphicsCaptureSession::IsSupported` are kept per process. Asking again for every session left memory and a system handle behind.
- Two commands on one line are refused. The second one was dropped, or typed as text.
- `fill #N "text"` replaces what a field holds.
- Windows: the text of editors such as Notepad is read, in short pieces, so that typing there can be confirmed. A long value keeps its start and its end.
- Windows: a background drag moves the mouse between button down and button up.
- Windows: a drop-down opens without taking the focus.
- Windows: after a field was filled in the app in front, the keyboard goes to that field. A key for Edge, Chrome or Electron behind another window is refused, because it would be dropped.
- Windows: a scroll that moved nothing is reported as such.
- Windows: an open folder is taken for File Explorer, not the taskbar.
- macOS: Passwords, Keychain Access and the system's password prompt count as password managers.
- macOS: the menu bar of the app in front is listed, though it is outside the app's windows.
- macOS: a field that holds no password may be focused in Background mode, because that does not bring its app to the front.
- The control list ends with the first named controls below the edge of the window, without a number.
