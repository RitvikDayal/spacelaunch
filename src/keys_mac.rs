//! Keys in the user's login keychain.

use std::ffi::c_void;
use std::ptr::{NonNull, null};

use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};

const FOUND: i32 = 0;
const NOT_FOUND: i32 = -25300;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: &'static CFString;
    static kSecClassGenericPassword: &'static CFString;
    static kSecAttrService: &'static CFString;
    static kSecAttrAccount: &'static CFString;
    static kSecValueData: &'static CFString;
    static kSecReturnData: &'static CFString;
    fn SecItemAdd(item: &CFDictionary, result: *mut *const c_void) -> i32;
    fn SecItemUpdate(query: &CFDictionary, change: &CFDictionary) -> i32;
    fn SecItemCopyMatching(query: &CFDictionary, result: *mut *const c_void) -> i32;
    fn SecItemDelete(query: &CFDictionary) -> i32;
}

type Entry<'a> = (&'a CFString, &'a CFType);

fn dictionary(all: &[Entry]) -> CFRetained<CFDictionary> {
    let (keys, values): (Vec<_>, Vec<_>) = all.iter().copied().unzip();
    let d = CFDictionary::from_slices(&keys, &values);
    // SAFETY: only the types of what it holds are forgotten.
    unsafe { CFRetained::cast_unchecked(d) }
}

/// What names one key, with `more`.
fn with<T>(place: &str, more: &[Entry], then: impl FnOnce(&CFDictionary) -> T) -> T {
    let (place, user) = (CFString::from_str(place), CFString::from_str("SpaceLaunch"));
    // SAFETY: constants of the framework.
    let (class, password, service, account) =
        unsafe { (kSecClass, kSecClassGenericPassword, kSecAttrService, kSecAttrAccount) };
    let mut all: Vec<Entry> = vec![
        (class, password.as_ref()),
        (service, (*place).as_ref()),
        (account, (*user).as_ref()),
    ];
    all.extend(more);
    then(&dictionary(&all))
}

fn said(status: i32, what: &str) -> Result<(), String> {
    match status {
        FOUND => Ok(()),
        n => Err(format!("The keychain did not {what} the key (error {n}).")),
    }
}

pub fn save(place: &str, key: &str) -> Result<(), String> {
    let key = CFData::from_bytes(key.as_bytes());
    // SAFETY: a constant, and calls with dictionaries that outlive them.
    let value: Entry = (unsafe { kSecValueData }, (*key).as_ref());
    let changed = with(place, &[], |q| unsafe { SecItemUpdate(q, &dictionary(&[value])) });
    if changed != NOT_FOUND {
        return said(changed, "save");
    }
    said(
        with(place, &[value], |q| unsafe { SecItemAdd(q, std::ptr::null_mut()) }),
        "save",
    )
}

pub fn get(place: &str) -> Option<String> {
    let mut found: *const c_void = null();
    // SAFETY: a constant, and one object that is ours to release.
    unsafe {
        let ask: Entry = (kSecReturnData, CFBoolean::new(true).as_ref());
        let status = with(place, &[ask], |q| SecItemCopyMatching(q, &mut found));
        let found = NonNull::new(found as *mut CFType).filter(|_| status == FOUND)?;
        let data = CFRetained::from_raw(found).downcast::<CFData>().ok()?;
        String::from_utf8(data.to_vec()).ok()
    }
}

pub fn remove(place: &str) -> Result<(), String> {
    // SAFETY: a plain call with a dictionary that outlives it.
    match with(place, &[], |q| unsafe { SecItemDelete(q) }) {
        NOT_FOUND => Ok(()),
        n => said(n, "remove"),
    }
}
