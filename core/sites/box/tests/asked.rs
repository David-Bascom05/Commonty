//! A site with a server as its visitors meet it: put on the box by its member's
//! device, its archive read out of the box's store, its server started by the
//! starter's own program. The hypervisor and its guest are made up.
#![cfg(target_os = "linux")]

use commonty_sites::bundle::Writer;
use commonty_sites::host::bring;
use commonty_sites::pack::Pack;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Server, Signed, Start};
use commonty_sites::rules::Rules;
use commonty_sites::way::TUNNEL;
use commonty_sites_box::asked::{router, Servers};
use commonty_sites_box::channel::SOCKET;
use commonty_sites_box::given::OnBox;
use commonty_sites_box::shown::Shown;
use commonty_sites_box::vm::{run, Config, HEAD};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use ed25519_dalek::SigningKey;
use std::fs;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixListener};

const SITE: &str = "shop--ann";

fn ann() -> SigningKey {
    SigningKey::from_bytes(&[30; 32])
}

fn public() -> [u8; 32] {
    ann().verifying_key().to_bytes()
}

/// Longer than two parts of a bundle, and no two of its chunks alike.
fn archive(n: u8) -> Vec<u8> {
    let mut x = n as u64;
    std::iter::repeat_with(|| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1); (x >> 33) as u8 }).take(9 << 20).collect()
}

async fn until(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {what}");
}

struct World {
    dir: tempfile::TempDir,
    store: Arc<dyn PieceStore>,
    shown: Arc<Shown>,
    front: SocketAddr,
}

impl World {
    async fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        for d in ["vms", "disks"] {
            fs::create_dir(at(d)).unwrap();
        }
        fs::set_permissions(at("vms"), fs::Permissions::from_mode(0o2755)).unwrap();
        // the starter keeps no PATH for it
        let sleep = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|p| p.join("sleep")).find(|p| p.is_file()).unwrap();
        fs::write(at("hypervisor"), format!("#!/bin/sh\necho x >> {}/started\nexec {} 1000\n", dir.path().display(), sleep.display())).unwrap();
        fs::set_permissions(at("hypervisor"), fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config { hypervisor: at("hypervisor"), guest: at("guest"), within: at("vms"), disks: at("disks"), cpus: 1, memory_mib: 512, spare_mib: 0, arrives_ms: 10_000, boots_ms: 10_000 };
        let starter = UnixListener::bind(at("1.sock")).unwrap();
        tokio::spawn(async move {
            while let Ok((s, _)) = starter.accept().await {
                let config = config.clone();
                tokio::spawn(async move { run(&config, s).await });
            }
        });
        let store: Arc<dyn PieceStore> = Arc::new(DirStore::create(&at("data")).unwrap());
        let shown = Arc::new(Shown::new(store.clone(), "sites.example", vec![], None));
        let servers = Servers { places: vec![at("1.sock")], within: at("vms"), most: 2, each_mib: 1, share: 25 };
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let front = l.local_addr().unwrap();
        let app = router(shown.sites.clone(), shown.clone(), servers);
        tokio::spawn(async move { axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await });
        World { dir, store, shown, front }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Ann's device makes `n` live; its deployment's id.
    fn show(&self, n: u8) -> String {
        let bundle = self.at(&format!("{n}.bundle"));
        fs::write(&bundle, [0; 16]).unwrap();
        let mut to = Writer::after(16, fs::OpenOptions::new().append(true).open(&bundle).unwrap());
        let mut p = Pack::new(TUNNEL);
        p.add("about.html", &mut &b"a file"[..], 1, &mut |b| to.put(b)).unwrap();
        p.add_server(&mut &archive(n)[..], 1, &mut |b| to.put(b)).unwrap();
        to.finish().unwrap();
        let start = Start { folder: String::new(), command: "npm start".into() };
        let server = p.server.map(|archive| Server { archive, start });
        let d = Deployment { site: SITE.into(), commit: String::new(), branch: String::new(), pull: None, built: 1, rules: Rules::default(), files: p.files, gzip: p.gzip, server };
        let d: Signed = d.sign(&ann());
        let live = Live::of(SITE, n as u64, &Choice::default(), &[Build { id: d.id(), turn: n as u64, pull: None }]);
        let given = OnBox(Arc::new(Scoped::new(self.store.clone(), &public())));
        bring(&given, &live, &live.sign(&ann()), &mut |_| Ok((d.clone(), bundle.clone()))).unwrap();
        d.id()
    }

    fn look(&self) {
        self.shown.look(&[("ann".into(), public())]);
    }

    /// The guest of `id`: says what it was asked and whether its disk is `n`'s
    /// archive.
    fn guest(&self, id: &str, n: u8) {
        let (folder, disk, started) = (self.at("vms").join(id), self.at("disks").join(format!("{id}.disk")), self.at("started"));
        let before = fs::read(&started).map_or(0, |b| b.len());
        tokio::spawn(async move {
            until("started", || fs::read(&started).map_or(0, |b| b.len()) > before && folder.exists()).await;
            let whole = fs::read(&disk).unwrap()[HEAD..].starts_with(&archive(n));
            let l = UnixListener::bind(folder.join(SOCKET)).unwrap();
            while let Ok((s, _)) = l.accept().await {
                let mut s = BufReader::new(s);
                let mut line = String::new();
                let _ = s.read_line(&mut line).await;
                let _ = s.write_all(b"OK 1\n").await;
                let mut asked = String::new();
                if s.read_line(&mut asked).await.is_ok_and(|n| n > 0) {
                    let says = format!("server {n}, whole {whole}: {}", asked.trim());
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{says}", says.len()).as_bytes()).await;
                }
            }
        });
    }

    async fn ask(&self, asked: &str) -> String {
        let mut s = TcpStream::connect(self.front).await.unwrap();
        s.write_all(format!("{asked} HTTP/1.1\r\nhost: {SITE}.sites.example\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    fn running(&self) -> Vec<String> {
        fs::read_dir(self.at("vms")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect()
    }

    fn started(&self) -> usize {
        fs::read_to_string(self.at("started")).map_or(0, |s| s.lines().count())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_visitor_wakes_the_server_and_a_new_deployment_has_its_own() {
    let w = World::new().await;
    let first = w.show(1);
    w.look();
    // a file wakes nobody
    assert!(w.ask("GET /about").await.ends_with("a file"));
    assert_eq!(w.started(), 0);
    w.guest(&first, 1);
    assert!(w.ask("GET /cart?a=b").await.ends_with("server 1, whole true: GET /cart?a=b HTTP/1.1"));
    assert!(w.ask("POST /cart").await.ends_with("server 1, whole true: POST /cart HTTP/1.1"));
    assert_eq!((w.started(), w.running()), (1, vec![first.clone()]));

    let second = w.show(2);
    w.look();
    w.guest(&second, 2);
    assert!(w.ask("GET /cart").await.ends_with("server 2, whole true: GET /cart HTTP/1.1"));
    // nobody is shown the first any more: it goes
    until("one left", || w.running() == [second.clone()]).await;

    // suspended: no answer, and its server goes too
    w.shown.sites.suspend([SITE.to_string()].into(), Default::default());
    assert!(w.ask("GET /cart").await.starts_with("HTTP/1.1 451"));
    until("none left", || w.running().is_empty()).await;
    assert_eq!(w.started(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_that_is_not_what_the_member_signed_starts_nothing() {
    fn parts(at: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(at).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { parts(&p, out) } else if fs::metadata(&p).unwrap().len() == 4 << 20 { out.push(p) }
        }
    }
    let w = World::new().await;
    w.show(1);
    w.look();
    let mut all = vec![];
    parts(&w.at("data"), &mut all);
    assert_eq!(all.len(), 2, "its whole parts");
    // one byte late in the archive
    all.sort();
    for p in all {
        let mut b = fs::read(&p).unwrap();
        *b.last_mut().unwrap() ^= 1;
        fs::write(&p, b).unwrap();
    }
    let began = std::time::Instant::now();
    assert!(w.ask("GET /cart").await.starts_with("HTTP/1.1 503"));
    assert!(began.elapsed() < Duration::from_secs(5), "it is told at once");
    assert_eq!(w.started(), 0);
    until("nothing left", || w.running().is_empty()).await;
    // files are answered as before
    assert!(w.ask("GET /about").await.ends_with("a file"));
}
