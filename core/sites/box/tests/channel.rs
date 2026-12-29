//! The way into a server's VM, with the hypervisor's side of it made up: what
//! the box asks and takes, and that nothing else gets through.
#![cfg(target_os = "linux")]

use commonty_sites_box::channel::{Channels, Limits, PORT, SOCKET};
use commonty_sites_box::forward::Stream;
use std::fs;
use std::io;
use std::os::unix::fs::{symlink, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

const SHORT: Limits = Limits { accepts: Duration::from_millis(300), lasts: Duration::from_secs(20), sent: 1000, taken: 1000 };

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

struct World {
    dir: tempfile::TempDir,
    channels: Channels,
}

fn world(limits: Limits) -> World {
    let dir = tempfile::tempdir().unwrap();
    // as a box's: what is made in it gets its group
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o2755)).unwrap();
    let channels = Channels::new(dir.path().to_path_buf(), limits);
    World { dir, channels }
}

impl World {
    /// The folder of a VM run by whoever runs this test.
    fn folder(&self, n: u8) -> std::path::PathBuf {
        let me = fs::metadata(self.dir.path()).unwrap();
        self.channels.make(&id(n), me.gid()).unwrap()
    }
    async fn fails(&self, n: u8) -> io::ErrorKind {
        self.channels.connect(&id(n)).await.err().expect("refused").kind()
    }
}

/// A hypervisor at `socket`: to each connection it says `accepts`, then
/// `says`, then gives back what it is sent.
fn hypervisor(socket: &Path, accepts: &'static str, says: String) {
    let l = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let says = says.clone();
            tokio::spawn(async move {
                let mut s = BufReader::new(s);
                let mut asked = String::new();
                s.read_line(&mut asked).await.unwrap();
                assert_eq!(asked, format!("CONNECT {PORT}\n"));
                let _ = s.write_all(format!("{accepts}{says}").as_bytes()).await;
                let mut b = [0; 100];
                while let Ok(n @ 1..) = s.read(&mut b).await {
                    let _ = s.write_all(&b[..n]).await;
                }
            });
        }
    });
}

async fn hears(s: &mut Box<dyn Stream>, n: usize) -> String {
    let mut b = vec![0; n];
    s.read_exact(&mut b).await.unwrap();
    String::from_utf8(b).unwrap()
}

#[tokio::test]
async fn each_deployment_is_reached_by_its_own_socket() {
    let w = world(SHORT);
    for n in [1, 2] {
        hypervisor(&w.folder(n).join(SOCKET), "OK 1073741824\n", format!("I am {n}"));
    }
    for n in [2, 1, 2] {
        let mut s = w.channels.connect(&id(n)).await.unwrap();
        // the server's first bytes are not lost with the hypervisor's line
        assert_eq!(hears(&mut s, 6).await, format!("I am {n}"));
        s.write_all(b"hello").await.unwrap();
        assert_eq!(hears(&mut s, 5).await, "hello");
    }
    // one that runs nothing, and what is no id
    assert_eq!(w.fails(3).await, io::ErrorKind::NotFound);
    let (up, long) = (format!("../{}", id(1)), id(1) + "0");
    for odd in ["", "..", "/", up.as_str(), long.as_str(), &id(0xab).to_uppercase()] {
        assert!(w.channels.connect(odd).await.is_err() && w.channels.folder(odd).is_err(), "{odd}");
    }
}

#[tokio::test]
async fn only_the_vms_user_and_the_sites_program_get_to_the_socket() {
    let w = world(SHORT);
    let folder = w.folder(1);
    let made = fs::metadata(&folder).unwrap();
    assert_eq!(made.mode() & 0o7777, 0o2750, "the user makes, the group passes through, others nothing");
    hypervisor(&folder.join(SOCKET), "OK 1\n", String::new());
    assert_eq!(fs::metadata(folder.join(SOCKET)).unwrap().gid(), made.gid());
    assert!(w.channels.connect(&id(1)).await.is_ok());
    // never one made over another's
    assert_eq!(w.channels.make(&id(1), made.gid()).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    // and none that would not be the sites program's to reach
    assert_eq!(w.channels.make(&id(2), made.gid() + 1).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert!(!w.dir.path().join(id(2)).exists());
    // a folder others can get into is not used at all
    for mode in [0o2751, 0o2754, 0o2757] {
        fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(w.fails(1).await, io::ErrorKind::PermissionDenied);
    }
}

// The hypervisor hands a guest that connects outwards to <socket>_<port>
#[tokio::test]
async fn the_guest_finds_nothing_of_the_box() {
    let w = world(SHORT);
    let folder = w.folder(1);
    hypervisor(&folder.join(SOCKET), "OK 1\n", String::new());
    let mut open = w.channels.connect(&id(1)).await.unwrap();
    open.write_all(b"x").await.unwrap();
    // while one is in use too, the box has put nothing there to connect to
    let there: Vec<_> = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(there, [SOCKET]);
    assert!(fs::metadata(folder.join(SOCKET)).unwrap().file_type().is_socket());
    // and where something did, the VM is not spoken to
    let _l = UnixListener::bind(folder.join(format!("{SOCKET}_80"))).unwrap();
    assert_eq!(w.fails(1).await, io::ErrorKind::PermissionDenied);
}

// The folder is the VM's user's: were the hypervisor taken over, it could
// point the box's own program at another program's socket
#[tokio::test]
async fn nothing_in_the_folder_leads_elsewhere() {
    let w = world(SHORT);
    let other = w.dir.path().join("the box's own");
    hypervisor(&other, "OK 1\n", String::new());
    let folder = w.folder(1);
    symlink(&other, folder.join(SOCKET)).unwrap();
    assert!(w.channels.connect(&id(1)).await.is_err());
    fs::remove_file(folder.join(SOCKET)).unwrap();
    fs::write(folder.join(SOCKET), "").unwrap();
    assert_eq!(w.fails(1).await, io::ErrorKind::PermissionDenied);
    // the folder itself a link
    symlink(&folder, w.dir.path().join(id(2))).unwrap();
    assert_eq!(w.fails(2).await, io::ErrorKind::PermissionDenied);
}

#[tokio::test]
async fn a_vm_that_does_not_accept_is_given_up() {
    let w = world(SHORT);
    let long = "O".repeat(200);
    for (n, says, kind) in [
        (1, "", io::ErrorKind::TimedOut),
        (2, "OK", io::ErrorKind::TimedOut),
        (3, "NO 1\n", io::ErrorKind::PermissionDenied),
        (4, "OK me\n", io::ErrorKind::PermissionDenied),
        (5, long.leak() as &str, io::ErrorKind::PermissionDenied),
    ] {
        hypervisor(&w.folder(n).join(SOCKET), says, String::new());
        assert_eq!(w.fails(n).await, kind, "{says}");
    }
    // it hangs up at once: no server listens in the guest
    let l = UnixListener::bind(w.folder(6).join(SOCKET)).unwrap();
    tokio::spawn(async move { while l.accept().await.is_ok() {} });
    assert!(w.channels.connect(&id(6)).await.is_err());
}

#[tokio::test]
async fn a_connection_ends_at_its_limits() {
    let w = world(SHORT);
    hypervisor(&w.folder(1).join(SOCKET), "OK 1\n", "a".repeat(5000));
    // taken: what is within the limit arrives, then an error, not an end
    let mut s = w.channels.connect(&id(1)).await.unwrap();
    let mut got = vec![];
    assert_eq!(s.read_to_end(&mut got).await.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert!(got.len() <= 1000, "{}", got.len());
    // sent
    hypervisor(&w.folder(2).join(SOCKET), "OK 1\n", String::new());
    let mut s = w.channels.connect(&id(2)).await.unwrap();
    s.write_all(&[b'a'; 1000]).await.unwrap();
    assert_eq!(s.write_all(b"a").await.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    // time, for one that says nothing
    let w = world(Limits { lasts: Duration::from_millis(200), ..SHORT });
    hypervisor(&w.folder(1).join(SOCKET), "OK 1\n", String::new());
    let mut s = w.channels.connect(&id(1)).await.unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(10), s.read_u8()).await.expect("it ends by itself");
    assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(s.write_all(b"a").await.unwrap_err().kind(), io::ErrorKind::TimedOut);
}
