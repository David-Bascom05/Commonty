
// Appended to app-v0.13's app/tauri/src/e2e.rs by back.sh: 0.13 itself
// opening a data folder a newer build has used
struct Kept(Option<serde_json::Value>);

impl commonty_accounts::transport::Transport for Kept {
    fn call(&self, method: &str, path: &str, _: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        let from = path.strip_prefix("/v1/log?from=").and_then(|q| q.split('&').next()?.parse::<usize>().ok());
        let (Some(mut log), "GET", Some(from)) = (self.0.clone(), method, from) else {
            return Err("connection refused".into());
        };
        let entries = log["entries"].as_array_mut().unwrap();
        entries.drain(..from.min(entries.len()));
        Ok(commonty_accounts::transport::Answer { status: 200, body: log.to_string().into_bytes() })
    }
}

#[test]
fn open_data_folder() {
    let Ok(dir) = std::env::var("OPEN_DATA") else { return };
    let dir = std::path::PathBuf::from(dir);
    let admin = std::fs::read_to_string(std::env::var("OPEN_ADMIN").unwrap()).unwrap().trim().to_string();
    let log = std::env::var("OPEN_LOG").ok().map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap());
    let answers = log.is_some();
    let d = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Kept(log)),
            owner: Some([3; 32]),
            admins: vec![admin],
            boxes: vec![],
            mail_url: None,
            mail_keys: vec![],
            names_key: None,
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    let name = d.status().username.expect("signed out");
    d.unlock(Some("654321")).expect("does not unlock");
    let s = d.status();
    assert!(s.unlocked);
    // as the way forward is held to (e2e_upgrade.rs): the account once the
    // service answers. Offline, 0.13 shows it only under a head the service
    // signed within the day, and the test's service signs none
    if answers {
        let account = s.account.expect("the account is gone");
        assert_eq!((account.username.as_str(), account.ways.len()), (name.as_str(), 1));
    }
    println!("OPENED {name}");
}
