# A folder the version before worked in

`data` is a folder of `src/e2e_back.rs`, with every kind of save waiting in
it, after the version before this one opened it, worked in it and locked it:
what going back to that version and then forward again finds.

To make it again, for another version before:

1. `DATA_OUT=<here>/data cargo test -p commonty-app-device --features testing --lib what_waits_is_all_there`
2. In a worktree of the version before, append this test to
   `app/device/src/saves.rs` and run
   `DATA_IN=<here>/data cargo test -p commonty-app-device --features testing --lib gone_back_to`

```rust
#[cfg(test)]
mod back {
    #[test]
    fn gone_back_to() {
        struct Mail;
        impl crate::hooks::Service for Mail {
            fn forget(&self, _: &crate::device::Device, _: u64) {}
        }
        crate::hooks::register("mail", &Mail);
        let d = crate::testing::again(std::path::Path::new(&std::env::var("DATA_IN").unwrap()));
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let s = d.saves("mail");
        let text = |n: &str| s.read(n).unwrap().map(|t| String::from_utf8(t.bytes).unwrap());
        assert_eq!(text("mail/drafts/typed").as_deref(), Some("Dear Bob, thursday"));
        assert_eq!(text("mail/drafts/new").as_deref(), Some("typed last"));
        assert_eq!(text("mail/drafts/gone"), None);
        d.with_client_mut(|c| {
            // a record as this version has it, changed as it does
            assert_eq!(c.get("mail/words").unwrap(), b"stored");
            c.put("mail/words", b"stored before").unwrap();
            let given = super::folder(&d.storage_dir()).give(c, true);
            // a file written whole is one it takes in too, but for one in the
            // app's hidden folder, which it does not know and leaves
            assert_eq!(c.get("mail/written").unwrap(), b"written too");
            assert!(c.get(".commonty/mail/written").is_err());
            Ok(given)
        })
        .unwrap();
        d.lock(commonty_app_core::lock::Why::Asked);
    }
}
```

3. Remove `data/commonty/lock` and `lock.who`.

The keys in it are made for the test and open nothing else.
