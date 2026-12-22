//! KeePass files written by other programs (KeePassXC 2.7.6's command line,
//! which made a KDBX 3.1 file, and pykeepass, which made KDBX 4 ones), opened by
//! our reader with the password they were made with. The fixtures hold made-up
//! data only
use commonty_passwords::import::kdbx;

fn file(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/kdbx/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn find<'a>(p: &'a commonty_passwords::import::Parsed, name: &str) -> &'a commonty_passwords::import::Entry {
    p.items.iter().find(|e| e.record["name"] == name).unwrap_or_else(|| panic!("{name} in {:?}", p.items.iter().map(|e| &e.record["name"]).collect::<Vec<_>>()))
}

#[test]
fn kdbx4_from_pykeepass() {
    let p = kdbx::parse(&file("py4.kdbx"), "test-pass", None).unwrap();
    assert_eq!(p.format, "KeePass KDBX 4");
    assert_eq!(p.items.len(), 4, "history is not imported");
    let bank = find(&p, "Bank");
    // protected values opened by the inner stream; custom fields kept, hidden ones marked
    assert_eq!((bank.record["login"]["password"].as_str(), bank.record["login"]["username"].as_str(), bank.record["notes"].as_str()), (Some("hunter2"), Some("ana"), Some("a note")));
    assert_eq!(bank.record["login"]["totp"], "otpauth://totp/Bank:ana?secret=JBSWY3DPEHPK3PXP&issuer=Bank");
    assert_eq!((bank.record["fields"][0]["name"].as_str(), bank.record["fields"][0]["type"].as_i64(), bank.record["fields"][1]["type"].as_i64()), (Some("PIN"), Some(1), Some(0)));
    assert_eq!(bank.folder.as_deref(), Some("Banks"));
    assert_eq!(bank.files, [("report.bin".to_string(), b"attachment bytes \x00\x01".to_vec())]);
    // a passkey, as the apps list it
    let pk = find(&p, "Passkey site");
    assert_eq!(pk.folder.as_deref(), Some("Banks/Savings"));
    let c = &pk.record["login"]["fido2Credentials"][0];
    assert_eq!((c["rpId"].as_str(), c["credentialId"].as_str(), c["userName"].as_str(), c["counter"].as_str()), (Some("pk.example"), Some("Y3JlZGVudGlhbA"), Some("ana"), Some("0")));
    assert_eq!(c["keyValue"], "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg");
    assert!(pk.record["fields"].as_array().unwrap().is_empty(), "passkey fields are not custom fields");
    assert_eq!(find(&p, "Just a note").record["type"], 2);
    assert_eq!(find(&p, "Changed").record["login"]["password"], "new", "the current value, not the history's");
}

#[test]
fn kdbx3_from_keepassxc() {
    let p = kdbx::parse(&file("kxc4.kdbx"), "test-pass", None).unwrap();
    assert_eq!(p.format, "KeePass KDBX 3.1");
    let e = find(&p, "KX entry");
    assert_eq!((e.record["login"]["password"].as_str(), e.record["login"]["username"].as_str(), e.record["notes"].as_str()), (Some("secretpw"), Some("ana"), Some("kx note")));
    assert_eq!(e.files, [("notes.txt".to_string(), b"file contents\n".to_vec())]);
}

#[test]
fn the_recycle_bin_is_not_imported() {
    let p = kdbx::parse(&file("py4-trash.kdbx"), "test-pass", None).unwrap();
    let names: Vec<&str> = p.items.iter().filter_map(|e| e.record["name"].as_str()).collect();
    assert_eq!(names, ["Kept"]);
}

#[test]
fn wrong_password_and_damage() {
    for n in ["py4.kdbx", "kxc4.kdbx"] {
        let f = file(n);
        for bad in ["wrong"] {
            assert!(kdbx::parse(&f, bad, None).unwrap_err().contains("wrong"), "{n} {bad:?}");
        }
        // bytes changed in the content, and, where the format authenticates the header
        // (KDBX 4), in the header too: refused, never a panic (a sample: each try runs
        // the key derivation)
        let from = if n == "py4.kdbx" { 14 } else { f.len() / 2 };
        let step = (f.len() - from) / 3;
        for i in (from..f.len()).step_by(step) {
            let mut g = f.clone();
            g[i] ^= 0x01;
            assert!(kdbx::parse(&g, "test-pass", None).is_err(), "{n}: a change at {i} went unnoticed");
        }
        // cut short
        for n in [20, f.len() - 1] {
            assert!(kdbx::parse(&f[..n], "test-pass", None).is_err());
        }
    }
}

// a file may not make the device do more work than it should: the key
// derivation's settings are checked before any of it is done
#[test]
fn hostile_key_derivation_is_refused_before_it_runs() {
    let f = file("py4.kdbx");
    let at = f.windows(10).position(|w| w == [0x05, 1, 0, 0, 0, b'M', 8, 0, 0, 0]).expect("Argon2's memory setting");
    let mut g = f.clone();
    g[at + 10..at + 18].copy_from_slice(&(1u64 << 42).to_le_bytes());
    let t = std::time::Instant::now();
    assert!(kdbx::parse(&g, "test-pass", None).unwrap_err().contains("more key derivation"));
    let at = f.windows(10).position(|w| w == [0x05, 1, 0, 0, 0, b'I', 8, 0, 0, 0]).expect("iterations");
    let mut g = f.clone();
    g[at + 10..at + 18].copy_from_slice(&1_000_000u64.to_le_bytes());
    assert!(kdbx::parse(&g, "test-pass", None).unwrap_err().contains("more key derivation"));
    assert!(t.elapsed().as_secs() < 2);
}
