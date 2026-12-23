//! Home-loss protection, on or off in this build: recovery commits and their
//! certificates, the account's mark, and the 90 days a box keeps what was
//! replaced or deleted (docs/design/storage.md, Home-loss protection).
//!
//! Off, a box answers that it keeps no retention and stores as release 0.46
//! did, and the app commits nothing, marks nothing and waits for nothing. The
//! mark is signed into the account for good, so it must not be made by a
//! release that cannot keep what it says.
//!
//! This is the one place that says so, for the box and the app. It is
//! compiled in: no setting, file or variable turns it. The tests of the
//! protection itself build with the feature.

/// Whether this build protects against losing a home.
pub const ON: bool = cfg!(feature = "home-loss-protection");

/// What an off build answers to a commit, a certificate or a latch.
pub fn refuse() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, "this release keeps no home-loss protection")
}
