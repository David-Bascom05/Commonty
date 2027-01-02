//! The iPhone's own parts (Sources/, in Swift), asked by name: `call` is the
//! whole door between the two languages, as `app/device/src/android.rs`'s is
//! to Kotlin. Bytes go in and bytes come out; a refusal comes as a word
//! (`Refusal`), so that no caller reads the system's sentences
#![cfg(target_os = "ios")]

use std::ffi::c_void;

/// Why the phone did not do it
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Refusal {
    /// the person said no, closed the question, or it went unanswered
    Person,
    /// the phone has no passcode: nothing here can be bound to the person
    NoPasscode,
    /// the key is not in this phone's Secure Enclave any more
    Gone,
    /// anything else, for the log and the person
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Person => write!(f, "not confirmed"),
            Refusal::NoPasscode => write!(f, "Set a passcode on this iPhone first"),
            Refusal::Gone => write!(f, "this iPhone's key is gone"),
            Refusal::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl From<Refusal> for String {
    fn from(r: Refusal) -> String {
        r.to_string()
    }
}

// Call.swift. `done` is called once, before it returns; not on the main
// thread when the answer waits for the person
unsafe extern "C" {
    fn commonty_ios_call(name: *const u8, name_len: usize, arg: *const u8, arg_len: usize, ctx: *mut c_void, done: extern "C" fn(*mut c_void, i32, *const u8, usize));
}

extern "C" fn take(ctx: *mut c_void, how: i32, bytes: *const u8, len: usize) {
    // SAFETY: `call` passed a live Option as `ctx`, and waits for this; the
    // bytes are Swift's until this returns
    let (out, bytes) = unsafe { (&mut *ctx.cast::<Option<(i32, Vec<u8>)>>(), if len == 0 { &[][..] } else { std::slice::from_raw_parts(bytes, len) }) };
    *out = Some((how, bytes.to_vec()));
}

/// Asks the phone for `name`. Waits for the answer, for the person's too: never
/// on the window's own thread
pub fn call(name: &str, arg: &[u8]) -> Result<Vec<u8>, Refusal> {
    let mut out: Option<(i32, Vec<u8>)> = None;
    // SAFETY: both slices and `out` outlive the call, which ends only after `take`
    unsafe { commonty_ios_call(name.as_ptr(), name.len(), arg.as_ptr(), arg.len(), (&raw mut out).cast(), take) };
    match out {
        Some((0, bytes)) => Ok(bytes),
        Some((1, _)) => Err(Refusal::Person),
        Some((2, _)) => Err(Refusal::NoPasscode),
        Some((3, _)) => Err(Refusal::Gone),
        Some((_, why)) => Err(Refusal::Failed(String::from_utf8_lossy(&why).into_owned())),
        None => Err(Refusal::Failed(format!("{name}: no answer"))),
    }
}
