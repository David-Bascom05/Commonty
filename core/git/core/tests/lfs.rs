use commonty_git_core::lfs::{oid_ok, pointer};
use proptest::prelude::*;

const OID: &str = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";

fn ptr(body: &str) -> Option<(String, u64)> {
    let b = body.as_bytes();
    pointer(b).map(|(at, n)| (String::from_utf8(b[at..at + 64].to_vec()).unwrap(), n))
}

#[test]
fn pointers_as_git_lfs_writes_them() {
    let p = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\nsize 12345\n");
    assert_eq!(ptr(&p), Some((OID.to_string(), 12345)));
    // an extension between, as git-lfs orders keys
    let p = format!(
        "version https://git-lfs.github.com/spec/v1\next-0-foo sha256:{OID}\noid sha256:{OID}\nsize 0\n"
    );
    assert_eq!(ptr(&p), Some((OID.to_string(), 0)));
}

#[test]
fn not_pointers() {
    let v = "version https://git-lfs.github.com/spec/v1\n";
    for bad in [
        String::new(),
        format!("oid sha256:{OID}\nsize 1\n"),
        format!("{v}oid sha256:{OID}\n"),
        format!("{v}size 1\n"),
        format!("{v}oid sha256:{OID}\nsize 1"),
        format!("{v}size 1\noid sha256:{OID}\n"),
        format!("{v}oid sha256:{}\nsize 1\n", OID.to_uppercase()),
        format!("{v}oid sha256:{}\nsize 1\n", &OID[..63]),
        format!("{v}oid sha1:{OID}\nsize 1\n"),
        format!("{v}oid sha256:{OID}\nsize -1\n"),
        format!("{v}oid sha256:{OID}\nsize 01\n"),
        format!("{v}oid sha256:{OID}\nsize 99999999999999999999\n"),
        format!("{v}oid sha256:{OID}\nsize 5000000001\n"),
        format!("{v}oid sha256:{OID}\nsize 1\nsize 2\n"),
        format!("{v}oid sha256:{OID}\noid sha256:{OID}\nsize 1\n"),
        format!("{v}oid sha256:{OID}\nsize 1\n{}\n", "x".repeat(1100)),
    ] {
        assert_eq!(ptr(&bad), None, "{bad:?}");
    }
    assert!(oid_ok(OID.as_bytes()));
    assert!(!oid_ok(b"../../etc/passwd"));
}

proptest! {
    // whatever the bytes, a pointer found names 64 lowercase hex inside them
    #[test]
    fn any_bytes(b in proptest::collection::vec(any::<u8>(), 0..1100)) {
        if let Some((at, _)) = pointer(&b) {
            prop_assert!(at + 64 <= b.len());
            prop_assert!(oid_ok(&b[at..at + 64]));
        }
    }

    #[test]
    fn any_oid_and_size(o in "[0-9a-f]{64}", n in 0u64..=5_000_000_000) {
        let p = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{o}\nsize {n}\n");
        prop_assert_eq!(ptr(&p), Some((o, n)));
    }
}
