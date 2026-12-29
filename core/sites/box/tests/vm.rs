//! A site's server in its VM, started and stopped by the box's own two
//! programs, with the hypervisor made up: what it is given, that the server
//! lasts as long as it is wanted, and that nothing of it is left after.
#![cfg(target_os = "linux")]

use commonty_sites::record::Start;
use commonty_sites_box::awake::Machine;
use commonty_sites_box::channel::{Channels, SOCKET};
use commonty_sites_box::vm::{run, Archive, Ask, Config, Vms, Waits, HEAD};
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

const ARCHIVE: &[u8] = b"what the build packed";

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn program(name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|p| p.join(name)).find(|p| p.is_file()).unwrap()
}

async fn until(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..500 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {what}");
}

struct World {
    dir: tempfile::TempDir,
    config: Config,
}

impl World {
    /// A box whose hypervisor writes down what it is told and its own number,
    /// then runs `then`.
    fn new(then: &str) -> World {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        fs::create_dir(at("vms")).unwrap();
        fs::set_permissions(at("vms"), fs::Permissions::from_mode(0o2755)).unwrap();
        fs::create_dir(at("disks")).unwrap();
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {0}/told\necho $$ > {0}/number\n{then}\n", dir.path().display());
        fs::write(at("hypervisor"), script).unwrap();
        fs::set_permissions(at("hypervisor"), fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config {
            hypervisor: at("hypervisor"),
            firmware: at("firmware"),
            image: at("image"),
            within: at("vms"),
            disks: at("disks"),
            cpus: 1,
            memory_mib: 512,
            spare_mib: 0,
            arrives_ms: 5_000,
            boots_ms: 5_000,
        };
        World { dir, config }
    }

    fn lasting() -> World {
        World::new(&format!("exec {} 1000", program("sleep").display()))
    }

    fn folder(&self, n: u8) -> PathBuf {
        self.config.within.join(id(n))
    }

    fn number(&self) -> Option<u32> {
        fs::read_to_string(self.dir.path().join("number")).ok()?.trim().parse().ok()
    }

    fn runs(&self) -> bool {
        self.number().is_some_and(|n| Path::new(&format!("/proc/{n}")).exists())
    }

    fn nothing_left(&self) -> bool {
        [&self.config.within, &self.config.disks].iter().all(|d| fs::read_dir(d).unwrap().next().is_none())
    }

    /// The starter as systemd runs it, once for each connection.
    fn vms(&self) -> Vms {
        // the first place is taken: it says nothing
        let taken = self.dir.path().join("taken.sock");
        let _ = fs::remove_file(&taken);
        let l = UnixListener::bind(&taken).unwrap();
        tokio::spawn(async move { while l.accept().await.is_ok() {} });
        let socket = self.dir.path().join("starter.sock");
        let l = UnixListener::bind(&socket).unwrap();
        let config = self.config.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let config = config.clone();
                tokio::spawn(async move { run(&config, s).await });
            }
        });
        let find = |_: &str| -> commonty_sites_box::awake::Doing<io::Result<Archive>> {
            Box::pin(async { Ok(Archive { start: Start { folder: "app".into(), command: "node server.js".into() }, size: ARCHIVE.len() as u64, bytes: Box::new(ARCHIVE) }) })
        };
        Vms::new(vec![taken, socket], Channels::new(self.config.within.clone(), Default::default()), Arc::new(find), Waits { starts: Duration::from_secs(20), stops: Duration::from_secs(10) })
    }

    /// The guest, once the hypervisor runs: it takes connections and says hello.
    fn guest(&self, n: u8) -> tokio::task::JoinHandle<()> {
        let (folder, number) = (self.folder(n), self.dir.path().join("number"));
        tokio::spawn(async move {
            until("started", || number.exists()).await;
            let l = UnixListener::bind(folder.join(SOCKET)).unwrap();
            // as Cloud Hypervisor makes it
            fs::set_permissions(folder.join(SOCKET), fs::Permissions::from_mode(0o700)).unwrap();
            while let Ok((s, _)) = l.accept().await {
                let mut s = BufReader::new(s);
                let mut line = String::new();
                if s.read_line(&mut line).await.is_ok() {
                    let _ = s.write_all(b"OK 1\nhello").await;
                }
            }
        })
    }
}

#[tokio::test]
async fn a_server_runs_from_its_first_word_to_its_last_and_leaves_nothing() {
    let w = World::lasting();
    let vms = w.vms();
    let guest = w.guest(1);
    // the disk is looked at before the server answers, while it is still there
    let (disk, within) = (w.config.disks.join(format!("{}.disk", id(1))), w.dir.path().join("number"));
    let looked = tokio::spawn(async move {
        until("started", || within.exists()).await;
        (fs::read(&disk).ok(), fs::metadata(&disk).ok().map(|m| m.mode() & 0o777))
    });
    vms.start(&id(1)).await.unwrap();
    if let (Some(b), mode) = looked.await.unwrap() {
        let end = b.iter().position(|b| *b == 0).unwrap();
        let ask: Ask = serde_json::from_slice(&b[..end]).unwrap();
        assert_eq!((ask.start.folder.as_str(), ask.start.command.as_str(), ask.size), ("app", "node server.js", ARCHIVE.len() as u64));
        assert!(b[HEAD..].starts_with(ARCHIVE) && b.len() % 4096 == 0);
        assert_eq!(mode, Some(0o600));
    }
    let mut hello = String::new();
    vms.connect(&id(1)).await.unwrap().read_to_string(&mut hello).await.unwrap();
    assert_eq!(hello, "hello");
    assert_eq!(fs::metadata(w.folder(1).join(SOCKET)).unwrap().mode() & 0o777, 0o660, "the sites program may connect, by its group");
    // no way out of it, nothing it may write, and its archive takes no room
    let told = fs::read_to_string(w.dir.path().join("told")).unwrap();
    assert!(!told.contains("--net") && !told.contains("--api-socket") && told.contains("--landlock"), "{told}");
    assert!(told.lines().filter(|l| l.starts_with("path=")).all(|l| l.contains("readonly=on")), "{told}");
    let left: Vec<_> = fs::read_dir(&w.config.disks).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(fs::read_link(&left[0]).unwrap(), w.folder(1), "which folder to clear if this one is killed");
    assert!(w.runs());
    vms.stop(&id(1)).await;
    assert!(!w.runs() && w.nothing_left());
    guest.abort();
}

#[tokio::test]
async fn none_starts_where_the_box_has_no_memory_free() {
    let mut w = World::lasting();
    w.config.spare_mib = 1 << 40;
    let vms = w.vms();
    assert!(vms.start(&id(1)).await.unwrap_err().to_string().contains("no memory free"));
    vms.stop(&id(1)).await;
    assert!(w.number().is_none() && w.nothing_left());
}

#[tokio::test]
async fn it_ends_with_the_program_that_asked() {
    let w = World::lasting();
    let vms = w.vms();
    let _guest = w.guest(1);
    vms.start(&id(1)).await.unwrap();
    drop(vms);
    until("ended", || !w.runs() && w.nothing_left()).await;
}

#[tokio::test]
async fn one_that_does_not_start_says_why_and_leaves_nothing() {
    let w = World::new("exit 1");
    let vms = w.vms();
    assert!(vms.start(&id(1)).await.unwrap_err().to_string().contains("ended before it answered"));
    vms.stop(&id(1)).await;
    assert!(w.nothing_left());

    let mut w = World::lasting();
    w.config.boots_ms = 200;
    let vms = w.vms();
    assert!(vms.start(&id(1)).await.unwrap_err().to_string().contains("did not answer in time"));
    vms.stop(&id(1)).await;
    assert!(!w.runs() && w.nothing_left());
}

#[tokio::test]
async fn what_a_killed_one_left_is_cleared_and_one_that_runs_is_let_be() {
    let w = World::lasting();
    fs::create_dir(w.folder(1)).unwrap();
    fs::write(w.folder(1).join(SOCKET), b"").unwrap();
    fs::write(w.config.disks.join(format!("{}.disk", id(1))), b"old").unwrap();
    let vms = w.vms();
    let _guest = w.guest(1);
    vms.start(&id(1)).await.unwrap();
    let first = w.number();
    fs::remove_file(w.dir.path().join("starter.sock")).unwrap();
    let again = w.vms();
    assert!(again.start(&id(1)).await.unwrap_err().to_string().contains("runs already"));
    again.stop(&id(1)).await;
    assert!(w.runs() && w.number() == first && w.folder(1).join(SOCKET).exists());
    vms.stop(&id(1)).await;
    assert!(w.nothing_left());
}

#[tokio::test]
async fn what_is_no_server_starts_nothing() {
    let w = World::lasting();
    let good = Ask { deployment: id(1), start: Start { folder: String::new(), command: "node a".into() }, size: 4 };
    let bad = [
        Ask { deployment: "../../etc".into(), ..good.clone() },
        Ask { size: 0, ..good.clone() },
        Ask { size: (256 << 20) + 1, ..good.clone() },
        Ask { start: Start { folder: "../..".into(), command: "x".into() }, ..good.clone() },
        Ask { start: Start { folder: String::new(), command: " ".into() }, ..good.clone() },
    ];
    let asks = bad.iter().map(|a| (serde_json::to_vec(a).unwrap(), true)).chain([(b"not json".to_vec(), true), (serde_json::to_vec(&good).unwrap(), false)]);
    for (mut head, whole) in asks {
        let (mut to, from) = UnixStream::pair().unwrap();
        let config = w.config.clone();
        let starter = tokio::spawn(async move { run(&config, from).await.is_err() });
        head.resize(HEAD, 0);
        let _ = to.write_all(&head).await;
        // the good one, cut off in the middle of its archive
        let _ = to.write_all(if whole { b"1234" } else { b"12" }).await;
        let _ = to.shutdown().await;
        assert!(starter.await.unwrap());
        // (what it left unread ends the connection with an error, after this)
        let mut said = [0; 200];
        let n = to.read(&mut said).await.unwrap();
        assert!(said[..n].starts_with(b"here\nno "), "{}", String::from_utf8_lossy(&said[..n]));
        assert!(w.number().is_none() && w.nothing_left());
    }
}
