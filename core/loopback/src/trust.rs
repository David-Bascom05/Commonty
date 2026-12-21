//! Putting the device's authority into the trust stores the Bitwarden apps
//! and browsers read (passwords.md, Local HTTPS). Linux: NSS stores, written
//! through NSS's own PKCS#11 module, never by editing their files. Windows,
//! macOS and Android come with steps 8 and 9

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// a shared NSS store: Chrome, Chromium, Edge, Brave, Electron apps
    /// (the Bitwarden desktop app among them)
    Nss,
    /// one Firefox profile's store
    Firefox,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub kind: Kind,
    pub dir: PathBuf,
    /// in words, for Settings: "Chrome, Edge and the Bitwarden app", "Firefox (default)"
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "why")]
pub enum Trust {
    Trusted,
    NotTrusted,
    /// the store is in use (Firefox open): close it and try again
    Busy(String),
    /// it cannot be written here (NSS missing, a damaged store)
    Unavailable(String),
}

/// The label the authority has in each store
pub const LABEL: &str = "Commonty Passwords on this device";

fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

// a Firefox home's profiles, as its profiles.ini lists them
fn firefox_profiles(home: &Path, label: &str, out: &mut Vec<Store>) {
    let Ok(ini) = std::fs::read_to_string(home.join("profiles.ini")) else { return };
    let mut name = String::new();
    let mut path: Option<String> = None;
    let mut relative = true;
    let mut flush = |name: &mut String, path: &mut Option<String>, relative: &mut bool| {
        if let Some(p) = path.take() {
            let dir = if *relative { home.join(&p) } else { PathBuf::from(&p) };
            // only profiles that exist; Firefox makes the store when it first runs
            if dir.join("prefs.js").exists() || dir.join("cert9.db").exists() {
                let shown = if name.is_empty() { p.clone() } else { name.clone() };
                out.push(Store { kind: Kind::Firefox, dir, name: format!("{label} ({shown})") });
            }
        }
        name.clear();
        *relative = true;
    };
    for line in ini.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            flush(&mut name, &mut path, &mut relative);
        } else if let Some(v) = line.strip_prefix("Name=") {
            name = v.to_string();
        } else if let Some(v) = line.strip_prefix("Path=") {
            path = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("IsRelative=") {
            relative = v != "0";
        }
    }
    flush(&mut name, &mut path, &mut relative);
}

/// The stores found in a person's home folder
pub fn stores(home: &Path) -> Vec<Store> {
    let mut out = vec![Store {
        kind: Kind::Nss,
        dir: home.join(".pki/nssdb"),
        name: "Chrome, Chromium, Edge, Brave and the Bitwarden desktop app".into(),
    }];
    for app in sub_dirs(&home.join("snap")) {
        let dir = app.join("current/.pki/nssdb");
        if dir.is_dir() {
            let n = app.file_name().unwrap_or_default().to_string_lossy().to_string();
            out.push(Store { kind: Kind::Nss, dir, name: format!("{n} (Snap)") });
        }
    }
    for app in sub_dirs(&home.join(".var/app")) {
        let dir = app.join(".pki/nssdb");
        if dir.is_dir() {
            let n = app.file_name().unwrap_or_default().to_string_lossy().to_string();
            out.push(Store { kind: Kind::Nss, dir, name: format!("{n} (Flatpak)") });
        }
    }
    firefox_profiles(&home.join(".mozilla/firefox"), "Firefox", &mut out);
    firefox_profiles(&home.join("snap/firefox/common/.mozilla/firefox"), "Firefox (Snap)", &mut out);
    firefox_profiles(&home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"), "Firefox (Flatpak)", &mut out);
    out
}

// Firefox holds a running profile with a `lock` link (`.parentlock` beside it)
fn busy(store: &Store) -> Option<String> {
    (store.kind == Kind::Firefox && std::fs::symlink_metadata(store.dir.join("lock")).is_ok())
        .then(|| "Firefox is open: close it, then trust again".to_string())
}

/// Whether the store trusts the authority
pub fn status(store: &Store, ca: &[u8]) -> Trust {
    if store.kind == Kind::Nss && !store.dir.join("cert9.db").exists() {
        return Trust::NotTrusted;
    }
    match nss::has(&store.dir, ca) {
        Ok(true) => Trust::Trusted,
        Ok(false) => busy(store).map(Trust::Busy).unwrap_or(Trust::NotTrusted),
        Err(e) => Trust::Unavailable(e),
    }
}

/// Puts the authority in the store, trusted to vouch for servers
pub fn install(store: &Store, ca: &[u8]) -> Result<(), String> {
    if let Some(b) = busy(store) {
        return Err(b);
    }
    if store.kind == Kind::Nss {
        std::fs::create_dir_all(&store.dir).map_err(|e| format!("{}: {e}", store.dir.display()))?;
    }
    nss::add(&store.dir, ca)
}

/// Takes the authority out of the store
pub fn remove(store: &Store, ca: &[u8]) -> Result<(), String> {
    if !store.dir.join("cert9.db").exists() {
        return Ok(());
    }
    if let Some(b) = busy(store) {
        return Err(b);
    }
    nss::remove(&store.dir, ca)
}

#[cfg(target_os = "linux")]
mod nss {
    //! NSS's softoken, opened at run time (it is wherever these browsers
    //! are), spoken to through PKCS#11, one store at a time
    use std::ffi::{c_void, CString};
    use std::path::Path;
    use std::sync::Mutex;

    type Ulong = libc::c_ulong;
    type Rv = Ulong;
    #[repr(C)]
    struct Attr {
        kind: Ulong,
        value: *mut c_void,
        len: Ulong,
    }
    #[repr(C)]
    struct InitArgs {
        create_mutex: *mut c_void,
        destroy_mutex: *mut c_void,
        lock_mutex: *mut c_void,
        unlock_mutex: *mut c_void,
        flags: Ulong,
        reserved: *mut c_void,
    }
    type Fp = *const c_void;
    // CK_FUNCTION_LIST, as far as C_FindObjectsFinal
    #[repr(C)]
    struct Functions {
        version: [u8; 2],
        initialize: Option<unsafe extern "C" fn(*mut InitArgs) -> Rv>,
        finalize: Option<unsafe extern "C" fn(*mut c_void) -> Rv>,
        _get_info: Fp,
        _get_function_list: Fp,
        get_slot_list: Option<unsafe extern "C" fn(u8, *mut Ulong, *mut Ulong) -> Rv>,
        _get_slot_info: Fp,
        _get_token_info: Fp,
        _get_mechanism_list: Fp,
        _get_mechanism_info: Fp,
        _init_token: Fp,
        init_pin: Option<unsafe extern "C" fn(Ulong, *const u8, Ulong) -> Rv>,
        _set_pin: Fp,
        open_session: Option<unsafe extern "C" fn(Ulong, Ulong, *mut c_void, *mut c_void, *mut Ulong) -> Rv>,
        close_session: Option<unsafe extern "C" fn(Ulong) -> Rv>,
        _close_all_sessions: Fp,
        _get_session_info: Fp,
        _get_operation_state: Fp,
        _set_operation_state: Fp,
        login: Option<unsafe extern "C" fn(Ulong, Ulong, *const u8, Ulong) -> Rv>,
        logout: Option<unsafe extern "C" fn(Ulong) -> Rv>,
        create_object: Option<unsafe extern "C" fn(Ulong, *mut Attr, Ulong, *mut Ulong) -> Rv>,
        _copy_object: Fp,
        destroy_object: Option<unsafe extern "C" fn(Ulong, Ulong) -> Rv>,
        _get_object_size: Fp,
        _get_attribute_value: Fp,
        _set_attribute_value: Fp,
        find_objects_init: Option<unsafe extern "C" fn(Ulong, *mut Attr, Ulong) -> Rv>,
        find_objects: Option<unsafe extern "C" fn(Ulong, *mut Ulong, Ulong, *mut Ulong) -> Rv>,
        find_objects_final: Option<unsafe extern "C" fn(Ulong) -> Rv>,
    }

    const CKF_OS_LOCKING_OK: Ulong = 2;
    const CKF_RW_SESSION: Ulong = 2;
    const CKF_SERIAL_SESSION: Ulong = 4;
    const CKA_CLASS: Ulong = 0;
    const CKA_TOKEN: Ulong = 1;
    const CKA_PRIVATE: Ulong = 2;
    const CKA_LABEL: Ulong = 3;
    const CKA_VALUE: Ulong = 0x11;
    const CKA_CERTIFICATE_TYPE: Ulong = 0x80;
    const CKA_ISSUER: Ulong = 0x81;
    const CKA_SERIAL_NUMBER: Ulong = 0x82;
    const CKA_SUBJECT: Ulong = 0x101;
    const CKO_CERTIFICATE: Ulong = 1;
    const CKC_X_509: Ulong = 0;
    // NSS's own: CKO_NSS + 3, CKA_TRUST + n, CKT_NSS + n
    const CKO_NSS_TRUST: Ulong = 0xCE53_4353;
    const CKA_TRUST: Ulong = 0xCE53_6350;
    const CKA_TRUST_SERVER_AUTH: Ulong = CKA_TRUST + 8;
    const CKA_TRUST_CLIENT_AUTH: Ulong = CKA_TRUST + 9;
    const CKA_TRUST_CODE_SIGNING: Ulong = CKA_TRUST + 10;
    const CKA_TRUST_EMAIL_PROTECTION: Ulong = CKA_TRUST + 11;
    const CKA_CERT_SHA1_HASH: Ulong = CKA_TRUST + 100;
    const CKA_CERT_MD5_HASH: Ulong = CKA_TRUST + 101;
    const CKT_NSS: Ulong = 0xCE53_4350;
    const CKT_NSS_TRUSTED_DELEGATOR: Ulong = CKT_NSS + 2;
    const CKT_NSS_MUST_VERIFY_TRUST: Ulong = CKT_NSS + 3;
    const CKR_OK: Rv = 0;
    const CKR_PIN_INCORRECT: Rv = 0xa0;
    const CKR_USER_ALREADY_LOGGED_IN: Rv = 0x100;
    const CKR_USER_PIN_NOT_INITIALIZED: Rv = 0x102;
    const CKR_USER_TYPE_INVALID: Rv = 0x103;
    const CKU_SO: Ulong = 0;
    const CKU_USER: Ulong = 1;

    // softoken is one module for the whole process: one store at a time
    static ONE: Mutex<()> = Mutex::new(());

    const PLACES: &[&str] = &[
        "libsoftokn3.so",
        "/usr/lib/x86_64-linux-gnu/libsoftokn3.so",
        "/usr/lib/aarch64-linux-gnu/libsoftokn3.so",
        "/usr/lib64/libsoftokn3.so",
        "/usr/lib/libsoftokn3.so",
        "/usr/lib/x86_64-linux-gnu/nss/libsoftokn3.so",
    ];

    struct Lib(*mut c_void);
    impl Drop for Lib {
        fn drop(&mut self) {
            // SAFETY: a handle dlopen gave, closed once
            unsafe { libc::dlclose(self.0) };
        }
    }

    fn open_lib() -> Result<(Lib, &'static Functions), String> {
        let extra = std::env::var("COMMONTY_SOFTOKN").ok();
        for place in extra.iter().map(String::as_str).chain(PLACES.iter().copied()) {
            let c = CString::new(place).map_err(|e| e.to_string())?;
            // SAFETY: a path in a C string; the handle is closed by Lib
            let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if h.is_null() {
                continue;
            }
            let lib = Lib(h);
            // NSS's softoken names its entry NSC_GetFunctionList (C_GetFunctionList too in builds with it)
            for sym in ["C_GetFunctionList", "NSC_GetFunctionList"] {
                let s = CString::new(sym).unwrap();
                // SAFETY: looking a symbol up in a handle we hold
                let f = unsafe { libc::dlsym(lib.0, s.as_ptr()) };
                if f.is_null() {
                    continue;
                }
                // SAFETY: the PKCS#11 entry point's signature
                let get: unsafe extern "C" fn(*mut *const Functions) -> Rv = unsafe { std::mem::transmute(f) };
                let mut list: *const Functions = std::ptr::null();
                // SAFETY: writes one pointer to a static table inside the library
                if unsafe { get(&mut list) } == CKR_OK && !list.is_null() {
                    // SAFETY: the table lives as long as the library, which outlives every use here
                    return Ok((lib, unsafe { &*list }));
                }
            }
        }
        Err("NSS is not on this computer (libsoftokn3)".into())
    }

    // NSS's parameters to softoken: the store's folder, read and write
    fn params(dir: &Path) -> Result<CString, String> {
        let d = dir.to_str().ok_or("the store's folder is not UTF-8")?;
        if d.contains('\'') || d.contains('"') {
            return Err("the store's folder has a quote in its name".into());
        }
        CString::new(format!(
            "configdir='sql:{d}' certPrefix='' keyPrefix='' secmod='secmod.db' flags=noModDB updatedir='' manufacturerID='Commonty' libraryDescription='Commonty' cryptoTokenDescription='' dbTokenDescription='NSS Certificate DB' cryptoSlotDescription='' dbSlotDescription='' FIPSSlotDescription='' FIPSTokenDescription=''"
        ))
        .map_err(|e| e.to_string())
    }

    struct Session<'a> {
        f: &'a Functions,
        h: Ulong,
    }

    impl Session<'_> {
        fn find(&self, template: &mut [Attr]) -> Result<Vec<Ulong>, String> {
            // SAFETY: a session we opened and a template of live buffers
            unsafe {
                check(self.f.find_objects_init.unwrap()(self.h, template.as_mut_ptr(), template.len() as Ulong), "find")?;
                let mut out = Vec::new();
                loop {
                    let mut got = [0 as Ulong; 16];
                    let mut n: Ulong = 0;
                    let rv = self.f.find_objects.unwrap()(self.h, got.as_mut_ptr(), 16, &mut n);
                    if rv != CKR_OK {
                        self.f.find_objects_final.unwrap()(self.h);
                        return Err(format!("find: {rv:#x}"));
                    }
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&got[..n as usize]);
                }
                self.f.find_objects_final.unwrap()(self.h);
                Ok(out)
            }
        }
    }

    fn check(rv: Rv, what: &str) -> Result<(), String> {
        if rv == CKR_OK {
            Ok(())
        } else {
            Err(format!("NSS {what}: error {rv:#x}"))
        }
    }

    // opens the store's token, runs `f` in a read-write session, and lets NSS go
    fn with_store<T>(dir: &Path, f: impl FnOnce(&Session) -> Result<T, String>) -> Result<T, String> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (_lib, fns) = open_lib()?;
        let p = params(dir)?;
        let mut args = InitArgs {
            create_mutex: std::ptr::null_mut(),
            destroy_mutex: std::ptr::null_mut(),
            lock_mutex: std::ptr::null_mut(),
            unlock_mutex: std::ptr::null_mut(),
            flags: CKF_OS_LOCKING_OK,
            reserved: p.as_ptr() as *mut c_void,
        };
        // SAFETY: each call below follows PKCS#11 with buffers that outlive it
        unsafe {
            check(fns.initialize.ok_or("no C_Initialize")?(&mut args), "initialise")?;
            let out = (|| {
                let mut n: Ulong = 0;
                check(fns.get_slot_list.unwrap()(1, std::ptr::null_mut(), &mut n), "slots")?;
                let mut slots = vec![0 as Ulong; n as usize];
                check(fns.get_slot_list.unwrap()(1, slots.as_mut_ptr(), &mut n), "slots")?;
                // softoken's store is its slot 2 (PRIVATE_KEY_SLOT_ID);
                // slot 1 holds no store
                let slot = slots.iter().take(n as usize).copied().find(|s| *s == 2).ok_or("the store has no certificate database")?;
                let mut h: Ulong = 0;
                check(
                    fns.open_session.unwrap()(slot, CKF_SERIAL_SESSION | CKF_RW_SESSION, std::ptr::null_mut(), std::ptr::null_mut(), &mut h),
                    "open",
                )?;
                let s = Session { f: fns, h };
                // trust is kept MACed under the store's password key, so it
                // is written logged in. A store without a password opens
                // with the empty one; a new store is given the empty one
                // first, as certutil -N --empty-password does. A store with
                // a password (Firefox's primary password) is never asked for it
                let login = |who: Ulong| fns.login.unwrap()(h, who, b"".as_ptr(), 0);
                let mut rv = login(CKU_USER);
                // a new store answers USER_TYPE_INVALID (no password key yet) or
                // PIN_NOT_INITIALIZED, as softoken versions differ
                if rv == CKR_USER_PIN_NOT_INITIALIZED || rv == CKR_USER_TYPE_INVALID {
                    let set = check(login(CKU_SO), "log in to the new store")
                        .and_then(|()| check(fns.init_pin.unwrap()(h, b"".as_ptr(), 0), "set the new store up"));
                    fns.logout.unwrap()(h);
                    if let Err(e) = set {
                        fns.close_session.unwrap()(h);
                        return Err(e);
                    }
                    rv = login(CKU_USER);
                }
                if rv != CKR_OK && rv != CKR_USER_ALREADY_LOGGED_IN {
                    fns.close_session.unwrap()(h);
                    return Err(if rv == CKR_PIN_INCORRECT {
                        "this store has a password of its own (Firefox's primary password): use its own Import".into()
                    } else {
                        format!("NSS log in: error {rv:#x}")
                    });
                }
                let r = f(&s);
                fns.close_session.unwrap()(h);
                r
            })();
            fns.finalize.unwrap()(std::ptr::null_mut());
            out
        }
    }

    fn attr<T>(kind: Ulong, v: &mut T) -> Attr {
        Attr { kind, value: v as *mut T as *mut c_void, len: std::mem::size_of::<T>() as Ulong }
    }

    fn bytes(kind: Ulong, v: &mut [u8]) -> Attr {
        Attr { kind, value: v.as_mut_ptr() as *mut c_void, len: v.len() as Ulong }
    }

    pub fn has(dir: &Path, ca: &[u8]) -> Result<bool, String> {
        with_store(dir, |s| {
            let mut class = CKO_CERTIFICATE;
            let mut value = ca.to_vec();
            let mut t = [attr(CKA_CLASS, &mut class), bytes(CKA_VALUE, &mut value)];
            if s.find(&mut t)?.is_empty() {
                return Ok(false);
            }
            let names = crate::tls::names(ca).ok_or("not a certificate")?;
            let (mut issuer, mut serial) = (names.issuer, names.serial);
            let mut class = CKO_NSS_TRUST;
            let mut t = [attr(CKA_CLASS, &mut class), bytes(CKA_ISSUER, &mut issuer), bytes(CKA_SERIAL_NUMBER, &mut serial)];
            Ok(!s.find(&mut t)?.is_empty())
        })
    }

    pub fn add(dir: &Path, ca: &[u8]) -> Result<(), String> {
        let names = crate::tls::names(ca).ok_or("not a certificate")?;
        with_store(dir, |s| {
            let (mut issuer, mut serial, mut subject) = (names.issuer.clone(), names.serial.clone(), names.subject.clone());
            let mut value = ca.to_vec();
            let mut label = super::LABEL.as_bytes().to_vec();
            let (mut yes, mut no, mut class, mut kind) = (1u8, 0u8, CKO_CERTIFICATE, CKC_X_509);
            let mut probe = [attr(CKA_CLASS, &mut class), bytes(CKA_VALUE, &mut value)];
            if s.find(&mut probe)?.is_empty() {
                let mut cert = [
                    attr(CKA_CLASS, &mut class),
                    attr(CKA_TOKEN, &mut yes),
                    attr(CKA_PRIVATE, &mut no),
                    attr(CKA_CERTIFICATE_TYPE, &mut kind),
                    bytes(CKA_LABEL, &mut label),
                    bytes(CKA_SUBJECT, &mut subject),
                    bytes(CKA_ISSUER, &mut issuer),
                    bytes(CKA_SERIAL_NUMBER, &mut serial),
                    bytes(CKA_VALUE, &mut value),
                ];
                let mut h: Ulong = 0;
                // SAFETY: a template of live buffers in our session
                check(unsafe { s.f.create_object.unwrap()(s.h, cert.as_mut_ptr(), cert.len() as Ulong, &mut h) }, "add the certificate")?;
            }
            let mut tclass = CKO_NSS_TRUST;
            let mut probe = [attr(CKA_CLASS, &mut tclass), bytes(CKA_ISSUER, &mut issuer), bytes(CKA_SERIAL_NUMBER, &mut serial)];
            for o in s.find(&mut probe)? {
                // SAFETY: an object handle from our own search
                check(unsafe { s.f.destroy_object.unwrap()(s.h, o) }, "replace the trust")?;
            }
            let mut sha1: Vec<u8> = <sha1::Sha1 as sha1::Digest>::digest(ca).to_vec();
            // softoken refuses a trust object without both
            let mut md5: Vec<u8> = crate::md5::md5(ca).to_vec();
            let (mut server, mut client, mut code, mut email) =
                (CKT_NSS_TRUSTED_DELEGATOR, CKT_NSS_MUST_VERIFY_TRUST, CKT_NSS_MUST_VERIFY_TRUST, CKT_NSS_MUST_VERIFY_TRUST);
            let mut trust = [
                attr(CKA_CLASS, &mut tclass),
                attr(CKA_TOKEN, &mut yes),
                attr(CKA_PRIVATE, &mut no),
                bytes(CKA_LABEL, &mut label),
                bytes(CKA_ISSUER, &mut issuer),
                bytes(CKA_SERIAL_NUMBER, &mut serial),
                bytes(CKA_CERT_SHA1_HASH, &mut sha1),
                bytes(CKA_CERT_MD5_HASH, &mut md5),
                attr(CKA_TRUST_SERVER_AUTH, &mut server),
                attr(CKA_TRUST_CLIENT_AUTH, &mut client),
                attr(CKA_TRUST_CODE_SIGNING, &mut code),
                attr(CKA_TRUST_EMAIL_PROTECTION, &mut email),
            ];
            let mut h: Ulong = 0;
            // SAFETY: a template of live buffers in our session
            check(unsafe { s.f.create_object.unwrap()(s.h, trust.as_mut_ptr(), trust.len() as Ulong, &mut h) }, "trust the certificate")
        })
    }

    pub fn remove(dir: &Path, ca: &[u8]) -> Result<(), String> {
        let names = crate::tls::names(ca).ok_or("not a certificate")?;
        with_store(dir, |s| {
            let (mut issuer, mut serial) = (names.issuer.clone(), names.serial.clone());
            let mut found = Vec::new();
            for mut class in [CKO_NSS_TRUST, CKO_CERTIFICATE] {
                let mut t = [attr(CKA_CLASS, &mut class), bytes(CKA_ISSUER, &mut issuer), bytes(CKA_SERIAL_NUMBER, &mut serial)];
                found.extend(s.find(&mut t)?);
            }
            for o in found {
                // SAFETY: an object handle from our own search
                check(unsafe { s.f.destroy_object.unwrap()(s.h, o) }, "remove")?;
            }
            Ok(())
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod nss {
    use std::path::Path;
    pub fn has(_dir: &Path, _ca: &[u8]) -> Result<bool, String> {
        Err("not on this system yet".into())
    }
    pub fn add(_dir: &Path, _ca: &[u8]) -> Result<(), String> {
        Err("not on this system yet".into())
    }
    pub fn remove(_dir: &Path, _ca: &[u8]) -> Result<(), String> {
        Err("not on this system yet".into())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn finds_stores() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        std::fs::create_dir_all(h.join("snap/chromium/current/.pki/nssdb")).unwrap();
        std::fs::create_dir_all(h.join("snap/other/current")).unwrap();
        std::fs::create_dir_all(h.join(".var/app/com.bitwarden.desktop/.pki/nssdb")).unwrap();
        let ff = h.join(".mozilla/firefox");
        std::fs::create_dir_all(ff.join("abc.default-release")).unwrap();
        std::fs::write(ff.join("abc.default-release/prefs.js"), "").unwrap();
        std::fs::create_dir_all(ff.join("gone.old")).unwrap();
        std::fs::write(
            ff.join("profiles.ini"),
            "[Install1]\nDefault=abc.default-release\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=abc.default-release\n\n[Profile1]\nName=old\nIsRelative=1\nPath=gone.old\n",
        )
        .unwrap();
        let found = stores(h);
        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, [
            "Chrome, Chromium, Edge, Brave and the Bitwarden desktop app",
            "chromium (Snap)",
            "com.bitwarden.desktop (Flatpak)",
            "Firefox (default-release)",
        ]);
        assert_eq!(found[3].dir, ff.join("abc.default-release"));
        // a running Firefox holds its profile
        std::os::unix::fs::symlink("127.0.0.1:+1234", ff.join("abc.default-release/lock")).unwrap();
        assert!(matches!(install(&found[3], b"x"), Err(e) if e.contains("Firefox is open")));
        // nothing to read in a store not made yet
        assert_eq!(status(&found[0], b"x"), Trust::NotTrusted);
    }
}
