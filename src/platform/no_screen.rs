//! Live needs the whole screen without what is never shared, which only the Windows part can give.
//! shortcut: Windows only; macOS and Linux need the same list of what is hidden first.

pub fn is_here() -> Result<(), String> {
    Err("Live is not on this system yet. It works on Windows so far.".into())
}

pub fn is_locked() -> bool {
    true
}

pub struct Screen;

impl Screen {
    pub fn start(_never: Vec<String>) -> Result<Screen, String> {
        is_here().map(|()| Screen)
    }

    pub fn take(&self) -> Option<Vec<u8>> {
        None
    }
}
