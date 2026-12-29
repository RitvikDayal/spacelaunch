//! API keys, kept by Windows or the Mac's keychain encrypted for this user. A key belongs to one
//! server: a changed setting cannot send it to another. Nothing prints a key.

use crate::agent::check_url;

const SHORTEST: usize = 8;
const LONGEST: usize = 2000;

/// The name a server's key is kept under.
fn place(url: &str) -> Result<String, String> {
    if check_url(url)? {
        return Err("a model on this computer needs no key".into());
    }
    let uri: ureq::http::Uri = url.parse().map_err(|_| "not a web address")?;
    let server = uri.authority().ok_or("not a web address")?;
    // "name@server" would hide where the key goes.
    if server.as_str().contains('@') {
        return Err("the address must not hold a user name".into());
    }
    Ok(format!("SpaceLaunch key for {}", server.as_str().to_lowercase()))
}

/// Why this cannot be a key. Never repeats it.
fn check(key: &str) -> Result<(), String> {
    match key.len() {
        n if n < SHORTEST => Err("That is too short to be a key. Copy the whole key and paste it again.".into()),
        n if n > LONGEST => Err("That is too long to be a key.".into()),
        _ if !key.bytes().all(|b| b.is_ascii_graphic()) => {
            Err("A key has no spaces or special letters. Copy only the key.".into())
        }
        _ => Ok(()),
    }
}

/// What the settings file was when it was last known to be the user's. Kept here
/// because an AI that uses a text editor can write files, but not this.
pub fn mark(file: &str) -> Option<String> {
    system::get(&format!("SpaceLaunch settings in {file}"))
}

pub fn set_mark(file: &str, mark: &str) -> Result<(), String> {
    system::save(&format!("SpaceLaunch settings in {file}"), mark)
}

pub fn save(url: &str, key: &str) -> Result<(), String> {
    check(key.trim())?;
    system::save(&place(url)?, key.trim())
}

/// Only for sending it to its server.
pub fn get(url: &str) -> Option<String> {
    system::get(&place(url).ok()?)
}

pub fn has(url: &str) -> bool {
    get(url).is_some()
}

pub fn remove(url: &str) -> Result<(), String> {
    system::remove(&place(url)?)
}

#[cfg(windows)]
pub(crate) mod system {
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PCWSTR, PWSTR};

    pub fn save(place: &str, key: &str) -> Result<(), String> {
        let mut name: Vec<u16> = place.encode_utf16().chain([0]).collect();
        let mut blob = key.as_bytes().to_vec();
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            // Stays on this computer, also when the account roams.
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: `entry` points into `name` and `blob`, which outlive the call.
        let saved = unsafe { CredWriteW(&entry, 0) };
        blob.fill(0);
        saved.map_err(|e| format!("Windows did not save the key: {}", e.message()))
    }

    pub fn get(place: &str) -> Option<String> {
        let mut found = std::ptr::null_mut();
        let name = HSTRING::from(place);
        // SAFETY: Windows fills `found`, which is read before it is freed once.
        unsafe {
            CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
            let c = &*found;
            let key = match c.CredentialBlob.is_null() {
                true => None,
                false => {
                    let blob = std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize);
                    let key = String::from_utf8(blob.to_vec()).ok();
                    blob.fill(0);
                    key
                }
            };
            CredFree(found.cast());
            key
        }
    }

    pub fn remove(place: &str) -> Result<(), String> {
        let name = HSTRING::from(place);
        // SAFETY: a plain call with a name that outlives it.
        match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => {
                Err(format!("Windows did not remove the key: {}", e.message()))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "keys_mac.rs"]
pub(crate) mod system;

/// shortcut: Windows and macOS only; elsewhere a key comes from the environment until
/// there is a tested way to the desktop's keyring.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) mod system {
    pub fn save(_: &str, _: &str) -> Result<(), String> {
        Err("Keys can be saved on Windows and macOS only so far. Use the environment variable from the README.".into())
    }
    pub fn get(_: &str) -> Option<String> {
        None
    }
    pub fn remove(_: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_belongs_to_one_server() {
        let at = |u| place(u).unwrap();
        assert_eq!(at("https://API.x.ai/v1"), at("https://api.x.ai/other"));
        assert_ne!(at("https://api.x.ai/v1"), at("https://api.x.ai.evil.example/v1"));
        assert_ne!(at("https://api.x.ai/v1"), at("https://api.x.ai:8443/v1"));
        for bad in [
            "http://api.x.ai/v1",
            "https://api.x.ai@evil.example/v1",
            "http://127.0.0.1:8080/v1",
        ] {
            assert!(place(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_refused_key_is_not_repeated() {
        for bad in [
            "tiny-1",
            "has a space inside",
            "line\nbreak-in-it",
            &"x".repeat(LONGEST + 1),
        ] {
            assert!(!check(bad).unwrap_err().contains(bad));
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_system_keeps_replaces_and_removes_it() {
        let url = format!("https://test-{}.invalid/v1", std::process::id());
        assert!(!has(&url));
        save(&url, " first-key-1 ").unwrap();
        save(&url, "second-key-2").unwrap();
        assert_eq!(get(&url).as_deref(), Some("second-key-2"));
        remove(&url).unwrap();
        assert!(!has(&url));
        remove(&url).unwrap();
    }
}
