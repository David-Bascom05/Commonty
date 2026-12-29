//! A site's deployment opened on the member's device, for them alone
//! (docs/design/sites.md, Previews only for members). A device alone, with one
//! box in memory, and a made-up site
use commonty_app_core::lock::Why;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::with_slow_box;
use commonty_git::repo::Fresh;
use commonty_git::sites::{self, Built};
use commonty_sites::{rules::Rules, way::TUNNEL};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

// what a browser on this device gets; none once nobody listens
fn asked(address: &str) -> Option<String> {
    let (host, port) = address.trim_start_matches("http://").trim_end_matches('/').rsplit_once(':')?;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port.parse().ok()?)).ok()?;
    write!(s, "GET / HTTP/1.1\r\nhost: {host}:{port}\r\nconnection: close\r\n\r\n").ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out).filter(|o| !o.is_empty())
}

fn archive(text: &str) -> Vec<u8> {
    let mut t = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(text.len() as u64);
    h.set_mode(0o644);
    t.append_data(&mut h, "commonty-site/index.html", text.as_bytes()).unwrap();
    t.into_inner().unwrap()
}

#[test]
fn a_members_preview_opens_on_their_device_and_closes_at_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    write_bound(tmp.path(), &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, _box) = with_slow_box(tmp.path());
    let owner = d.with_client(|c| Ok(c.owner())).unwrap();
    commonty_git::order::set(&owner, Some(std::sync::Arc::new(crate::gitworld::MemoryOrder::default())));
    use crate::prelude::*;
    d.git_in(None, crate::git::action(serde_json::json!({ "do": "create", "repo": "garden" })).unwrap()).unwrap();
    let id = d
        .with_client_mut(|c| {
            let f = Fresh::sync(c, 0);
            sites::set_up(c, "garden", "garden--maria", "main", Rules::default(), None, &f)?;
            let built = Built { commit: &"c".repeat(40), branch: "beans", pull: Some(2), turn: 1, now: 1_000, at_home: true, after: Default::default(), again: false };
            Ok(sites::deploy(c, "garden", &built, &mut &archive("a draft")[..], TUNNEL, &f)?.ok_or("nothing deployed")?.id)
        })
        .unwrap();

    let address = crate::sites::open(&d, "garden", &id).unwrap();
    assert!(asked(&address).unwrap().ends_with("a draft"));
    assert_eq!(crate::sites::open(&d, "garden", &id).unwrap(), address, "pressed again");
    assert!(crate::sites::open(&d, "garden", &"0".repeat(64)).is_err());

    d.lock(Why::Asked);
    let began = Instant::now();
    while asked(&address).is_some() {
        assert!(began.elapsed() < Duration::from_secs(30), "open after the lock");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(crate::sites::open(&d, "garden", &id).is_err(), "locked");
}
