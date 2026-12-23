// The box's own program, started again with the users service away, and
// nothing new in the log for weeks (docs/design/storage.md, Placement): its
// members read what they stored for a day from the service's last answer
use commonty_accounts::transport::Local;
use commonty_accounts::users::Users;
use commonty_accounts::Speaker;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_storage::boxes::{owner_prefix, PieceStore};
use commonty_storage::kept;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::wire::now;
use ed25519_dalek::SigningKey;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOUR: u64 = 3600;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

// what is between the box and the users service: closed, nothing answers
fn door(to: String, open: Arc<AtomicBool>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for from in l.incoming().flatten().filter(|_| open.load(Ordering::SeqCst)) {
            let Ok(on) = TcpStream::connect(&to) else { continue };
            for (mut a, mut b) in [(from.try_clone().unwrap(), on.try_clone().unwrap()), (on, from)] {
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut a, &mut b);
                    let _ = b.shutdown(std::net::Shutdown::Write);
                });
            }
        }
    });
    format!("http://{at}")
}

struct Running(Child, RemoteStore);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(dir: &Path, users: &str, admin: &str) -> Running {
    let listen = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let hex = |k: SigningKey| hex::encode(k.verifying_key().to_bytes());
    let cfg = dir.join("box.json");
    let settings = serde_json::json!({
        "listen": listen, "data": dir.join("data"), "state_dir": dir.join("state"), "key_file": dir.join("key"),
        "name": "box", "transport": false, "users": users, "users_owner": hex(key(200)), "users_every": 1,
        "users_names_key": hex(key(77)), "control_key": hex(key(78)), "admin_keys": [admin],
    });
    std::fs::write(&cfg, settings.to_string()).unwrap();
    let log = std::fs::File::options().create(true).append(true).open(dir.join("log")).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_commonty-storage-box"))
        .arg("--config").arg(&cfg).arg("serve")
        .stdout(Stdio::null()).stderr(log).spawn().unwrap();
    let said = |dir: &Path| std::fs::read_to_string(dir.join("log")).unwrap_or_default();
    let began = Instant::now();
    while TcpStream::connect(&listen).is_err() {
        assert!(began.elapsed() < Duration::from_secs(20), "the box did not start: {}", said(dir));
        std::thread::sleep(Duration::from_millis(50));
    }
    let me = SigningKey::from_bytes(&std::fs::read(dir.join("key")).unwrap()[..32].try_into().unwrap()).verifying_key().to_bytes();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    Running(child, RemoteStore::new(me, Arc::new(key(2)), vec![Route::Direct(format!("http://{listen}"))]))
}

#[test]
fn a_box_started_again_with_the_users_service_away_serves_its_members_for_a_day() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir(dir.join("state")).unwrap();
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let public = admin.public_key().to_openssh().unwrap();
    // one member, signed up three weeks ago, and nothing since
    let fleet = Speaker::public(&key(200));
    let local = Local::new(Service::new(fleet, vec![public.clone()]));
    *local.now.lock().unwrap() = now() - 21 * 24 * HOUR;
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, vec![public.clone()]);
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&u.state().unwrap(), &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
    u.sign_up(&key(1), "ann", &key(2), &key(3), None).unwrap();
    let service = commonty_accounts_worker::local::serve_at("127.0.0.1:0", local.service.clone()).unwrap();
    let open = Arc::new(AtomicBool::new(true));
    let users = door(service.to_string(), open.clone());

    let file = format!("{}index/x", owner_prefix(&Speaker::public(&key(2))));
    let other = format!("{}index/y", owner_prefix(&Speaker::public(&key(2))));
    let note = dir.join("state/clock-seen");
    let line = || kept::read_twice(&note, |b| String::from_utf8(b.to_vec()).ok()).unwrap().unwrap_or_default();
    // the log copied as the box does it on its transport (network.rs), which
    // is off here: it takes one port of the machine
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let log = commonty_storage_net::network::log_from(&agent, &users, 0).unwrap();
    let signers = commonty_network::kept::Signers {
        owner: fleet,
        admins: vec![public.clone()],
        names: Speaker::public(&key(77)),
        controller: Speaker::public(&key(78)),
    };
    let (_, refused) = commonty_network::kept::Keeper::new(signers, Some(dir.join("network-records.json"))).take(&log, now());
    assert!(refused.is_empty(), "{refused:?}");
    let running = start(dir, &users, &public);
    running.1.put(&file, b"kept").unwrap();
    // the answer noted
    let began = Instant::now();
    while line().split(' ').count() < 4 {
        assert!(began.elapsed() < Duration::from_secs(60), "not noted: {}", std::fs::read_to_string(dir.join("log")).unwrap());
        let _ = running.1.get(&file);
        std::thread::sleep(Duration::from_millis(500));
    }
    drop(running);

    open.store(false, Ordering::SeqCst);
    // the answer as many hours ago as said, the clock having gone on
    let heard = |hours: u64| {
        let was = line();
        let words: Vec<&str> = was.split(' ').collect();
        let at = now() - hours * HOUR;
        kept::write_twice(&note, format!("{at} {at} {} {}", words[2], words[3]).as_bytes()).unwrap();
        let r = start(dir, &users, &public);
        (r.1.get(&file).ok(), r.1.put(&other, b"new").is_ok())
    };
    assert_eq!(heard(0), (Some(b"kept".to_vec()), true), "just now: as with the service");
    assert_eq!(heard(2), (Some(b"kept".to_vec()), false), "two hours: reading, no saving");
    assert_eq!(heard(2), (Some(b"kept".to_vec()), false), "another start changes nothing");
    assert_eq!(heard(25), (None, false), "past the day: nobody");
    // the service is back
    open.store(true, Ordering::SeqCst);
    let r = start(dir, &users, &public);
    assert_eq!(r.1.get(&file).unwrap(), b"kept");
    r.1.put(&other, b"new").unwrap();
}
