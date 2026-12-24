# A release's data folder

`0.N` here is what app-v0.N wrote when someone signed up, read by
`src/e2e_upgrade.rs`. When a release is tagged, add its folder; none is
removed, since someone may still update from it (raise the range the test
names).

`back.sh` runs the same test and then has 0.13 (built from its tag, with
`open.rs`) open each folder again after this build has used it.

In a worktree of the tag, append this test to the end-to-end tests
(`app/device/src/e2e.rs`; before 0.14, `app/tauri/src/e2e.rs`), then run
`cargo build -p commonty` and
`DATA_OUT=<here>/0.N cargo test write_data_folder`. Where sign-up has changed
since, make the account as that release's own first test does (before 0.11,
`SignIn::Create { pin: pin() }` alone: no recovery key is typed back).

```rust
#[test]
fn write_data_folder() {
    use commonty_accounts::transport::Transport as _;
    let out = std::env::var("DATA_OUT").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public.clone()],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let made = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = made.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("laptop");
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();
    let log = Http::new(&url).call("GET", "/v1/log?from=0&limit=1000&fresh=1", b"").unwrap();
    d.lock(Why::Asked);
    drop(d);
    std::fs::create_dir_all(&out).unwrap();
    assert!(Command::new("cp").arg("-a").arg(w.tmp.path().join("laptop")).arg(format!("{out}/data")).status().unwrap().success());
    std::fs::write(format!("{out}/log.json"), &log.body).unwrap();
    std::fs::write(format!("{out}/admin.pub"), format!("{admin_public}\n")).unwrap();
}
```

The keys in these folders are made for the test and open nothing else.
