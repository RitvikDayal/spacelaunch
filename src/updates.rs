//! Tells the user of a newer release, and installs it when they say so.

use crate::orb::voice;
use std::path::{Path, PathBuf};
use std::time::Duration;

const RELEASES: &str = "https://github.com/RitvikDayal/spacelaunch/releases";
const SETUP: &str = "spacelaunch-setup-x64.exe";
const OURS: &str = env!("CARGO_PKG_VERSION");
/// Far more than the installer has.
const MOST: u64 = 500 << 20;

/// How this copy gets a newer version.
#[derive(Debug, PartialEq)]
pub enum Way {
    /// It came from the installer, which can do it again.
    Installer,
    /// The user downloads it like the first time.
    Page,
}

/// None for a copy from the Microsoft Store, which does this itself.
pub fn way() -> Option<Way> {
    way_of(&std::env::current_exe().ok()?)
}

fn way_of(us: &Path) -> Option<Way> {
    if us
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"))
    {
        return None;
    }
    let installed = cfg!(windows) && us.with_file_name("unins000.exe").is_file();
    Some(if installed { Way::Installer } else { Way::Page })
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// The version that this address of a release names, when it is newer than `than`.
fn newer(address: &str, than: &str) -> Option<String> {
    let version = address.strip_prefix(RELEASES)?.strip_prefix("/tag/v")?;
    (numbers(version)? > numbers(than)?).then(|| version.into())
}

/// Ask GitHub for the newest release. It learns no more than from any visit to the page.
pub fn look() -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        // Where it leads is the answer.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("SpaceLaunch")
        .build()
        .into();
    let answer = agent
        .head(format!("{RELEASES}/latest"))
        .call()
        .map_err(|e| e.to_string())?;
    let to = answer.headers().get("location").and_then(|l| l.to_str().ok());
    Ok(newer(to.ok_or("GitHub named no release")?, OURS))
}

pub fn page(version: &str) -> String {
    format!("{RELEASES}/tag/v{version}")
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spacelaunch/update"))
}

/// The checksum of the installer in the list that every release has.
fn sum_in(list: &str) -> Option<&str> {
    let line = list.lines().find_map(|l| {
        l.split_once(' ')
            .filter(|(_, n)| n.trim_start_matches([' ', '*']) == SETUP)
    });
    line.map(|(sum, _)| sum)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Download the installer of this version and check it. `more`: so many bytes came.
pub fn get(version: &str, more: impl FnMut(u64) -> bool) -> Result<PathBuf, String> {
    let from = format!("{RELEASES}/download/v{version}/");
    let list = ureq::get(format!("{from}SHA256SUMS"))
        .config()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .call()
        .and_then(|mut a| a.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    let sum = sum_in(&list).ok_or("the release has no checksum for the installer")?;
    let dir = folder().ok_or("no folder for the download")?.join(version);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    voice::fetch(&dir, &from, SETUP, MOST, &sum.to_lowercase(), more)?;
    Ok(dir.join(SETUP))
}

/// In the folder of an installer: it is about to run, and it ran.
const STARTED: &str = "started";
const ENDED: &str = "ended";

/// Install it once this program has ended, and open the orb again, the old one if that failed.
#[cfg(windows)]
pub fn install(setup: &Path) -> Result<(), String> {
    use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    let orb = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("spacelaunch-orb.exe");
    let line = after_us(setup, &orb).ok_or("the name of a folder has a sign that Windows would read as a command")?;
    // The program that opened us waits until nobody holds these, and is replaced too.
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: our own handles; one that is missing only gives an error.
        unsafe {
            if let Ok(h) = GetStdHandle(which) {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    std::fs::write(setup.with_file_name(STARTED), "").map_err(|e| e.to_string())?;
    run_hidden(&line).map(drop)
}

/// With a slash in its own path, cmd would take the rest of that for a switch.
#[cfg(windows)]
fn run_hidden(line: &str) -> Result<std::process::Child, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("no Windows folder")?);
    Command::new(root.join(r"System32\cmd.exe"))
        .raw_arg(line)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn install(_: &Path) -> Result<(), String> {
    Err("only on Windows".into())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn after_us(setup: &Path, orb: &Path) -> Option<String> {
    let ended = setup.with_file_name(ENDED);
    let (setup, orb, ended) = (setup.to_str()?, orb.to_str()?, ended.to_str()?);
    // Inside quotes only these still mean something.
    if [setup, orb].iter().any(|p| p.contains(['"', '%'])) {
        return None;
    }
    // The orb first gets the time to close itself.
    Some(format!(
        "/d /v:off /s /c \"ping -n 4 127.0.0.1 >nul & start \"\" /wait \"{setup}\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART & echo.>\"{ended}\" & start \"\" \"{orb}\"\""
    ))
}

/// What to say after an update; it also deletes the installer.
pub fn done() -> Option<String> {
    if way() != Some(Way::Installer) {
        return None;
    }
    let mut said = None;
    for dir in std::fs::read_dir(folder()?).ok()?.flatten() {
        if clear(&dir.path(), Duration::from_secs(24 * 3600)) {
            said = Some(told(&dir.file_name().to_string_lossy()));
        }
    }
    said
}

/// Delete an installer; says whether it ran to its end. One that still waits or runs
/// stays, as the user can open the orb before that.
fn clear(dir: &Path, longest: Duration) -> bool {
    let started = dir.join(STARTED);
    let age = started
        .metadata()
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().unwrap_or_default());
    let ended = dir.join(ENDED).exists();
    if age.is_ok_and(|a| a < longest) && !ended {
        return false;
    }
    for f in [SETUP, STARTED, ENDED] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    voice::drop_parts(dir, Duration::from_secs(3600));
    let _ = std::fs::remove_dir(dir);
    ended
}

fn told(version: &str) -> String {
    if version == OURS {
        format!("SpaceLaunch {OURS} is installed.")
    } else {
        format!("The update to {version} did not work. You still have {OURS}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_counts() {
        let at = |v: &str| format!("{RELEASES}/tag/v{v}");
        for (there, ours, is) in [
            ("0.15.0", "0.14.2", true),
            ("0.14.10", "0.14.9", true),
            ("1.0.0", "0.99.99", true),
            ("0.14.2", "0.14.2", false),
            ("0.14.1", "0.14.2", false),
            ("0.15", "0.14.2", false),
            ("0.15.0-beta", "0.14.2", false),
            ("0.15.0/../../evil", "0.14.2", false),
        ] {
            assert_eq!(newer(&at(there), ours).is_some(), is, "{there} for {ours}");
        }
        assert_eq!(newer("https://example.com/releases/tag/v9.0.0", "0.14.2"), None);
        assert_eq!(newer(RELEASES, "0.14.2"), None, "no release yet");
    }

    #[test]
    fn takes_only_the_sum_of_the_installer() {
        let (a, b) = ("a".repeat(64), "B".repeat(64));
        let list = format!("{a}  spacelaunch-linux-x64.tar.gz\n{b} *{SETUP}\n");
        assert_eq!(sum_in(&list), Some(&*b));
        assert_eq!(sum_in(&format!("{a}  not-{SETUP}\n")), None);
        assert_eq!(sum_in(&format!("short  {SETUP}\n")), None);
    }

    /// With stand-ins for the installer and the orb: each notes that it ran. No sign
    /// like & in the folder: `start` runs a script, unlike a program, through another cmd.
    #[test]
    #[cfg(windows)]
    fn waits_then_installs_then_opens_the_orb() {
        let dir = std::env::temp_dir().join(format!("spacelaunch Tom \u{e9} {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (setup, orb, log) = (dir.join("setup.cmd"), dir.join("orb.cmd"), dir.join("log.txt"));
        // `exit`, as `start` leaves a window open after a script.
        std::fs::write(
            &setup,
            "@echo setup %1>>\"%~dp0log.txt\"\r\n@ping -n 2 127.0.0.1 >nul\r\n@echo end>>\"%~dp0log.txt\"\r\n@exit\r\n",
        )
        .unwrap();
        std::fs::write(&orb, "@echo orb>>\"%~dp0log.txt\"\r\n@exit\r\n").unwrap();
        let began = std::time::Instant::now();
        let line = after_us(&setup, &orb).unwrap().replace("start \"\"", "start \"\" /b");
        let mut child = run_hidden(&line).unwrap();
        while !log.exists() && began.elapsed().as_secs() < 20 {
            std::thread::sleep(Duration::from_millis(50));
        }
        let waited = began.elapsed();
        child.wait().unwrap();
        let mut said = String::new();
        while !said.contains("orb") && began.elapsed().as_secs() < 30 {
            std::thread::sleep(Duration::from_millis(100));
            said = std::fs::read_to_string(&log).unwrap_or_default();
        }
        let lines: Vec<_> = said.lines().map(str::trim).collect();
        assert_eq!(lines, ["setup /VERYSILENT", "end", "orb"]);
        assert!(
            waited > Duration::from_secs(2),
            "{waited:?}: the orb is still open then"
        );
        assert!(dir.join(ENDED).exists());
        for f in [setup, orb, log, dir.join(ENDED)] {
            std::fs::remove_file(f).unwrap();
        }
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn clears_only_what_is_over() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-clear-{}", std::process::id()));
        let fill = |files: &[&str]| {
            std::fs::create_dir_all(&dir).unwrap();
            for f in files {
                std::fs::write(dir.join(f), "").unwrap();
            }
        };
        let long = Duration::from_secs(600);
        fill(&[SETUP]);
        assert!(!clear(&dir, long) && !dir.exists(), "stopped by the user: no update");
        fill(&[SETUP, STARTED]);
        assert!(!clear(&dir, long) && dir.join(SETUP).exists(), "it still waits to run");
        assert!(
            !clear(&dir, Duration::ZERO) && !dir.exists(),
            "the computer went off: not known"
        );
        fill(&[SETUP, STARTED, ENDED]);
        assert!(clear(&dir, long) && !dir.exists(), "it ran");
    }

    #[test]
    fn a_folder_cannot_add_a_command() {
        let orb = Path::new(r"C:\Users\Tom & Ann\spacelaunch-orb.exe");
        let line = after_us(Path::new(r"C:\Users\Tom & Ann\setup.exe"), orb).unwrap();
        assert!(
            line.contains("\"C:\\Users\\Tom & Ann\\setup.exe\" /VERYSILENT"),
            "{line}"
        );
        assert_eq!(after_us(Path::new("C:\\%x%\\setup.exe"), orb), None);
    }

    #[test]
    fn knows_how_a_copy_is_updated() {
        assert_eq!(way_of(Path::new("/nowhere/spacelaunch")), Some(Way::Page));
        #[cfg(windows)]
        {
            let dir = std::env::temp_dir().join(format!("spacelaunch-way-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("unins000.exe"), "").unwrap();
            assert_eq!(way_of(&dir.join("spacelaunch.exe")), Some(Way::Installer));
            std::fs::remove_file(dir.join("unins000.exe")).unwrap();
            std::fs::remove_dir(&dir).unwrap();
        }
        assert_eq!(way_of(Path::new("/Program Files/WindowsApps/x/spacelaunch.exe")), None);
        assert!(told(OURS).contains("is installed") && told("99.0.0").contains("did not work"));
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_names_the_newest_release() {
        println!("{:?}", look().unwrap());
    }
}
