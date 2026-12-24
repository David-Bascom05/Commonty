// The certificate goes into the browsers' stores by NSS, opened at run time
// with the system's own libraries, inside a program that carries its own
// SQLite. This is the one test binary linked as the app is, so it is the one
// that sees the two together (core/loopback's own tests have no SQLite).

use commonty_loopback::trust::Trust;
use commonty_loopback::Certificate;

#[test]
fn the_certificate_is_trusted_from_inside_the_app() {
    let home = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".pki/nssdb")).unwrap();
    let cert = Certificate::new(data.path(), Some(home.path().to_path_buf()));
    cert.ensure().unwrap();
    if let Err(e) = cert.trust() {
        // as core/loopback's tests: a computer with no NSS has no such store
        assert!(e.contains("libsoftokn3") && std::env::var_os("COMMONTY_TRUST_TEST").is_none(), "{e}");
        return;
    }
    let stores = cert.status();
    assert!(!stores.is_empty() && stores.iter().all(|s| s.trust == Trust::Trusted), "{stores:?}");
}
