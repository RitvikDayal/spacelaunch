//! The few things the orb needs from the desktop that the window library lacks.

#[cfg(windows)]
mod os {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, POINT};
    use windows::Win32::Graphics::Dwm::{DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow};
    use windows::Win32::Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, SPI_GETCLIENTAREAANIMATION,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, SystemParametersInfoW,
    };
    use windows::core::HSTRING;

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

    /// Whether this key (a Windows key number) is held.
    pub fn held(key: i32) -> bool {
        // SAFETY: only reads key state.
        unsafe { GetAsyncKeyState(key) < 0 }
    }

    pub fn escape_down() -> bool {
        held(VK_ESCAPE.0 as i32)
    }

    /// Either button: which one is the main one depends on the user's settings.
    pub fn button_down() -> bool {
        held(VK_LBUTTON.0 as i32) || held(VK_RBUTTON.0 as i32)
    }

    /// The usable part of the screen at a point: left, top, right, bottom.
    pub fn screen_at([x, y]: [f32; 2]) -> Option<[f32; 4]> {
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
        let r = info.rcWork;
        ok.as_bool()
            .then_some([r.left, r.top, r.right, r.bottom].map(|v| v as f32))
    }

    /// Move one of our windows to a pixel. Points would be off between
    /// monitors with different scaling.
    pub fn place(title: &str, [x, y]: [f32; 2]) -> bool {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a stale or missing handle makes the call fail, nothing more.
        unsafe {
            FindWindowW(None, &HSTRING::from(title))
                .is_ok_and(|h| SetWindowPos(h, None, x as i32, y as i32, 0, 0, flags).is_ok())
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

#[cfg(not(windows))]
mod os {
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
    pub fn button_down() -> bool {
        true // not known here, so what the window library says counts
    }
    pub fn held(_: i32) -> bool {
        true // here the shortcut library says when it is let go
    }
    pub fn screen_at(_: [f32; 2]) -> Option<[f32; 4]> {
        None
    }
    pub fn place(_: &str, _: [f32; 2]) -> bool {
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
}

pub use os::*;
