//! Opens the orb without the black window a console program gets. The Start
//! menu entry points here; `spacelaunch` itself must stay a console program,
//! because AI apps talk to it through its input and output.
#![windows_subsystem = "windows"]

use std::process::Command;

fn main() {
    let Ok(us) = std::env::current_exe() else { return };
    let program = us.with_file_name(if cfg!(windows) {
        "spacelaunch.exe"
    } else {
        "spacelaunch"
    });
    let start = |what: &str| {
        let mut c = Command::new(&program);
        c.arg(what);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    // The settings window says what is wrong with the settings.
    if start("orb")
        .output()
        .is_ok_and(|o| !o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("already open"))
    {
        let _ = start("settings").spawn();
    }
}
