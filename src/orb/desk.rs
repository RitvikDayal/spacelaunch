//! The few things the orb needs from the desktop that the window library lacks.

#[cfg(windows)]
mod os {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow};
    use windows::Win32::Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        ScreenToClient,
    };
    use windows::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::Win32::System::Threading::CreateMutexW;

    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
        RegSetKeyValueW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow, PostMessageW, SPI_GETCLIENTAREAANIMATION, SW_SHOWNOACTIVATE,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
        SystemParametersInfoW, WM_MOUSEMOVE, WS_EX_TOPMOST, WindowFromPoint,
    };
    use windows::core::{HSTRING, w};

    /// Whether no other orb runs for this user, from whatever folder and with
    /// whatever settings. The mark stays until this program ends.
    pub fn is_first(name: &str) -> bool {
        // SAFETY: plain calls. The handle is left open on purpose.
        unsafe {
            let mark = CreateMutexW(None, false, &HSTRING::from(format!(r"Local\{name}")));
            mark.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS
        }
    }

    #[test]
    fn only_one_is_first() {
        let name = format!("spacelaunch test {}", std::process::id());
        assert!(is_first(&name));
        assert!(!is_first(&name));
    }

    /// Where the user's pointer is, in pixels.
    pub fn pointer() -> Option<[f32; 2]> {
        let mut p = POINT::default();
        // SAFETY: writes to a local that outlives the call.
        unsafe { GetCursorPos(&mut p) }.ok()?;
        Some([p.x as f32, p.y as f32])
    }

    /// Say where the pointer is to a window that let it by: Windows only tells of
    /// movement, and a click without a place would do nothing.
    pub fn say_pointer(title: &str) {
        // SAFETY: a missing window skips the call; the message carries a place by value.
        unsafe {
            let mut p = POINT::default();
            let Ok(h) = FindWindowW(None, &HSTRING::from(title)) else {
                return;
            };
            // Where another window covers it, Windows says at once that the pointer
            // left, and this would go on without end.
            if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == h && ScreenToClient(h, &mut p).as_bool() {
                // The same place as the last one would count for nothing.
                for x in [p.x + 1, p.x] {
                    let place = (p.y << 16) | (x & 0xffff);
                    let _ = PostMessageW(Some(h), WM_MOUSEMOVE, WPARAM(0), LPARAM(place as isize));
                }
            }
        }
    }

    /// Whether this key (a Windows key number) is held.
    pub fn held(key: i32) -> bool {
        // SAFETY: only reads key state.
        unsafe { GetAsyncKeyState(key) < 0 }
    }

    /// Only right now: an Escape the AI sends to an app is over at once, and is not the user's.
    pub fn escape_down() -> bool {
        held(VK_ESCAPE.0 as i32)
    }

    /// Either button: which one is the main one depends on the user's settings.
    pub fn button_down() -> bool {
        held(VK_LBUTTON.0 as i32) || held(VK_RBUTTON.0 as i32)
    }

    /// The usable part of the screen at a point: left, top, right, bottom.
    pub fn screen_at(at: [f32; 2]) -> Option<[f32; 4]> {
        monitor(at).map(|m| edges(m.rcWork))
    }

    /// The same with the taskbar.
    pub fn whole_screen_at(at: [f32; 2]) -> Option<[f32; 4]> {
        monitor(at).map(|m| edges(m.rcMonitor))
    }

    fn edges(r: RECT) -> [f32; 4] {
        [r.left, r.top, r.right, r.bottom].map(|v| v as f32)
    }

    fn monitor([x, y]: [f32; 2]) -> Option<MONITORINFO> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let p = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: `info` has its size set and outlives the call.
        let ok = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info) };
        ok.as_bool().then_some(info)
    }

    /// Move one of our windows to a pixel, and give it a size in pixels. Points
    /// would be off between monitors with different scaling.
    pub fn place(title: &str, [x, y]: [f32; 2], size: Option<[f32; 2]>) -> bool {
        let keep = if size.is_none() { SWP_NOSIZE } else { Default::default() };
        let flags = keep | SWP_NOZORDER | SWP_NOACTIVATE;
        let [w, h] = size.unwrap_or_default();
        // SAFETY: a stale or missing handle makes the call fail, nothing more.
        unsafe {
            FindWindowW(None, &HSTRING::from(title))
                .is_ok_and(|window| SetWindowPos(window, None, x as i32, y as i32, w as i32, h as i32, flags).is_ok())
        }
    }

    /// The window the user works in, unless it is one of ours.
    pub fn front() -> Option<isize> {
        let mut pid = 0;
        // SAFETY: a window that is gone gives process 0, which is not ours either.
        let h = unsafe { GetForegroundWindow() };
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        (pid != 0 && pid != std::process::id()).then_some(h.0 as isize)
    }

    /// Put that window above the others, without the keyboard. False: it is gone.
    pub fn raise(window: isize) -> bool {
        // SAFETY: a stale handle makes the calls fail, nothing more.
        unsafe {
            let (h, flags) = (HWND(window as *mut _), SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            let stays = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            // "On top" alone is ignored while another app is in use; above all and back again is not.
            IsWindow(Some(h)).as_bool()
                && SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, flags).is_ok()
                && (stays || SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags).is_ok())
        }
    }

    /// Give the keyboard back to that window.
    pub fn give_back(front: isize) {
        // SAFETY: a stale handle makes the call fail, nothing more.
        let _ = unsafe { SetForegroundWindow(HWND(front as *mut _)) };
    }

    /// Let what is behind this window show where nothing is drawn. The window
    /// library asks for this too, but for a second window it does not last.
    pub fn see_through(title: &str) {
        // SAFETY: a missing window skips the call; the region is freed after it.
        unsafe {
            let Ok(h) = FindWindowW(None, &HSTRING::from(title)) else {
                return;
            };
            let region = CreateRectRgn(0, 0, -1, -1);
            let nothing = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: true.into(),
                hRgnBlur: region,
                fTransitionOnMaximized: false.into(),
            };
            let _ = DwmEnableBlurBehindWindow(h, &nothing);
            let _ = DeleteObject(region.into());
        }
    }

    /// The user turned animations off in Windows.
    pub fn calm() -> bool {
        let mut on = 1i32;
        // SAFETY: this setting writes one BOOL.
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut on).cast()),
                Default::default(),
            )
        };
        read.is_ok() && on == 0
    }

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn read(root: HKEY, key: &str, name: &str) -> Option<String> {
        let mut text = [0u16; 512];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: the size given is that of the buffer, which outlives the call.
        let done = unsafe {
            RegGetValueW(
                root,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        done.ok().ok()?;
        let end = text.iter().position(|c| *c == 0)?;
        Some(String::from_utf16_lossy(&text[..end]))
    }

    /// Windows keeps the microphone from desktop apps.
    pub fn mic_blocked() -> bool {
        const MIC: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
        let apps = format!(r"{MIC}\NonPackaged");
        [
            (HKEY_LOCAL_MACHINE, MIC),
            (HKEY_CURRENT_USER, MIC),
            (HKEY_CURRENT_USER, &apps),
        ]
        .iter()
        .any(|(root, key)| read(*root, key, "Value").is_some_and(|v| v == "Deny"))
    }

    /// The program that opens the orb without a console; not in every copy.
    fn starter() -> Option<String> {
        let path = std::env::current_exe().ok()?.with_file_name("spacelaunch-orb.exe");
        // What a copy from the Store writes to the registry, only that copy sees.
        let from_store = path.components().any(|c| c.as_os_str() == "WindowsApps");
        (path.is_file() && !from_store).then(|| format!("\"{}\"", path.display()))
    }

    /// Whether it opens when the user signs in. None when this copy cannot.
    pub fn starts_with_system() -> Option<bool> {
        let us = starter()?;
        Some(read(HKEY_CURRENT_USER, RUN, "SpaceLaunch").is_some_and(|v| v == us))
    }

    pub fn start_with_system(on: bool) -> Result<(), String> {
        let us = starter().ok_or("this copy has no program that starts the orb")?;
        if starts_with_system() == Some(on) {
            return Ok(());
        }
        let text: Vec<u16> = us.encode_utf16().chain([0]).collect();
        let run = HSTRING::from(RUN);
        // SAFETY: the size given is that of the text, which ends in a zero and outlives the call.
        let done = unsafe {
            if on {
                let size = size_of_val(&text[..]) as u32;
                let text = Some(text.as_ptr().cast());
                RegSetKeyValueW(HKEY_CURRENT_USER, &run, w!("SpaceLaunch"), REG_SZ.0, text, size)
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, &run, w!("SpaceLaunch"))
            }
        };
        done.ok().map_err(|e| e.message())
    }

    /// Close the console Windows opened just for us; keep the user's own.
    pub fn drop_console() {
        // SAFETY: plain calls; the list holds one entry.
        unsafe {
            if GetConsoleProcessList(&mut [0]) == 1 {
                let _ = FreeConsole();
                // They still name the closed console, and a program started
                // with them fails: "The request is not supported".
                for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                    let _ = SetStdHandle(id, HANDLE::default());
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "desk_mac.rs"]
mod os;

#[cfg(not(any(windows, target_os = "macos")))]
mod os {
    pub fn raise(_: isize) -> bool {
        true
    }
    // shortcut: only `link::is_open` finds another orb here, so not one with its own settings folder.
    pub fn is_first(_: &str) -> bool {
        true
    }
    pub fn pointer() -> Option<[f32; 2]> {
        None
    }
    pub fn escape_down() -> bool {
        false
    }
    pub fn say_pointer(_: &str) {}
    pub fn button_down() -> bool {
        true // not known here, so what the window library says counts
    }
    pub fn held(_: i32) -> bool {
        true // here the shortcut library says when it is let go
    }
    pub fn screen_at(_: [f32; 2]) -> Option<[f32; 4]> {
        None
    }
    pub fn whole_screen_at(_: [f32; 2]) -> Option<[f32; 4]> {
        None
    }
    pub fn place(_: &str, _: [f32; 2], _: Option<[f32; 2]>) -> bool {
        false
    }
    pub fn front() -> Option<isize> {
        None
    }
    pub fn give_back(_: isize) {}
    pub fn see_through(_: &str) {}
    pub fn calm() -> bool {
        false
    }
    pub fn drop_console() {}
    pub fn mic_blocked() -> bool {
        false
    }
    pub fn starts_with_system() -> Option<bool> {
        None
    }
    pub fn start_with_system(_: bool) -> Result<(), String> {
        Ok(())
    }
}

pub use os::*;
