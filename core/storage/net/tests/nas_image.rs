//! The image a person loads (core/nas/package.nix), started by Docker with the
//! very text the app gives them: let in, read, started again, taken away.
//! Needs Docker with the image loaded: tests/nas/image.nix runs it.
//! COMMONTY_TRY_AT is where the container reaches this machine; without it
//! the container shares this machine's network
#![cfg(target_os = "linux")]
use commonty_nas::compose::compose;
use commonty_nas::client::{self, addr, Me};
use commonty_nas::proto::{Folder, Order};
use commonty_nas::Key;
use commonty_nas::join::Relays;
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, KeySigner, Keys};
use commonty_storage_net::relay_gate::{token, RelayGate};
use commonty_storage_net::removed::{RootGate, RootSource};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::relay::{probe, Relay, RelayCert};
use commonty_transport::{Conn, Kind, NodeKey, Peer, RelaySpec, Roster, Transport};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

struct Member1(Key);
impl RootSource for Member1 {
    fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
        Ok([(self.0, self.0)].into())
    }
}

fn docker(args: &[&str]) -> String {
    let o = Command::new("docker").args(args).output().unwrap();
    assert!(o.status.success(), "docker {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned()
}

// the container and its volume, gone however the test ends
struct Up<'a>(&'a Path);
impl Up<'_> {
    fn new(f: &Path) -> Up<'_> {
        docker(&["compose", "-p", "commonty-try", "-f", f.to_str().unwrap(), "up", "-d"]);
        Up(f)
    }
}
impl Drop for Up<'_> {
    fn drop(&mut self) {
        eprintln!("{}", docker(&["logs", "commonty-nas"]));
        docker(&["compose", "-p", "commonty-try", "-f", self.0.to_str().unwrap(), "down", "-v"]);
    }
}

async fn dial(t: &IrohTransport, may: &Roster, key: &Key, relays: &Relays, alpn: &[u8]) -> Conn {
    may.set(NodeKey(*key), Peer { kind: Kind::Device, name: String::new(), owner: String::new() });
    for _ in 0..60 {
        if let Ok(c) = t.dial(&addr(key, relays), alpn).await {
            return c;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("the NAS is not reached: {}", docker(&["logs", "commonty-nas"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs Docker and the image: tests/nas/image.nix"]
async fn the_image_runs_with_the_text_the_app_gives() {
    let there = std::env::var("COMMONTY_TRY_AT").ok();
    let at: IpAddr = there.as_deref().unwrap_or("127.0.0.1").parse().unwrap();
    let key = FileDeviceKey::from_secret([1; 32]);
    let root = Keys::generate().unwrap();
    let mut a = Account::new(root.owner());
    let member = Member { id: 1, name: "phone".into(), sign: key.public(), seal: key.seal_public() };
    a.append(root.signer(), 0, root.recovery_public(), vec![member], &root.gen0(), None, &[]).unwrap();
    let chain = a.encode();

    let boxed = FileDeviceKey::from_secret([91; 32]);
    let boxes = Roster::new();
    boxes.set(NodeKey(boxed.public()), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    let gate = RelayGate::new(boxes, Some(Arc::new(RootGate::new(Box::new(Member1(a.owner)), 0))));
    let cert = RelayCert::make().unwrap();
    let listener = std::net::TcpListener::bind((at, 0)).unwrap();
    let tcp = listener.local_addr().unwrap();
    let url = RelaySpec::new(tcp, 0, cert.pin()).url;
    let relay = Relay::spawn_public_on(listener, (at, 0).into(), &cert, &[url], gate, 0).await.unwrap();
    let spec = RelaySpec::new(tcp, relay.quic_addr().unwrap().port(), cert.pin());
    probe(&spec, boxed.signing_key().to_bytes()).await.unwrap();
    let relays = Relays { urls: vec![], pinned: vec![spec.to_string()] };

    let may = Roster::new();
    let mut c = Config::new(key.signing_key().to_bytes(), may.clone());
    (c.relay_only, c.pinned, c.relay_token) = (true, vec![spec], Some(token(&chain)));
    let phone = IrohTransport::bind(c).await.unwrap();
    assert!(phone.online(Duration::from_secs(20)).await);
    let me = Me { owner: a.owner, chain: &chain, device: &key };

    // two folders on the NAS, as a person has them: the names are not simple
    let d = tempfile::tempdir().unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let dirs = ["films", "Anna's $HOME: \"1\""].map(|n| d.path().join(n));
    for f in &dirs {
        std::fs::create_dir(f).unwrap();
    }
    let film: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
    std::fs::write(dirs[1].join("film.mkv"), &film).unwrap();

    let (j, by) = me.text(&relays).unwrap();
    let mut text = compose("Attic", "1000:100", &dirs.clone().map(|p| p.to_str().unwrap().to_string()), &j.encode()).unwrap();
    if there.is_none() {
        text = text.replace("    user:", "    network_mode: host\n    user:");
    }
    let f = d.path().join("compose.yaml");
    std::fs::write(&f, text).unwrap();
    let _up = Up::new(&f);
    let is = docker(&["inspect", "-f", "{{.Config.User}} {{.HostConfig.ReadonlyRootfs}} {{.HostConfig.Privileged}} {{.HostConfig.CapDrop}} {{len .HostConfig.PortBindings}}", "commonty-nas"]);
    assert_eq!(is.trim(), "1000:100 true false [ALL] 0");

    let conn = dial(&phone, &may, &by, &relays, commonty_nas::join::ALPN).await;
    let (h, nas) = client::hello(&conn, &by).await.unwrap();
    let name = "Anna's $HOME: \"1\"";
    assert_eq!(h.folders, [name, "films"]);
    let order = Order { number: 1, name: "Attic".into(), open: [(name.to_string(), Folder {})].into() };
    client::allow(&conn, me.call(&nas, &relays, order)).await.unwrap();
    conn.close("done");

    // read, also after the NAS was off
    for again in [false, true] {
        if again {
            docker(&["restart", "commonty-nas"]);
        }
        let conn = dial(&phone, &may, &nas, &relays, commonty_nas::proto::ALPN).await;
        let mut got = vec![];
        client::read(&conn, name, "film.mkv", 0, 1 << 30, &mut got).await.unwrap();
        assert!(got == film);
        conn.close("done");
    }
    let conn = dial(&phone, &may, &nas, &relays, commonty_nas::proto::ALPN).await;
    client::forget(&conn).await.unwrap();
    for _ in 0..40 {
        if docker(&["logs", "commonty-nas"]).contains("This NAS was taken away.") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("it was not taken away");
}
