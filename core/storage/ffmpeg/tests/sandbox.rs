use commonty_storage_ffmpeg::serve::{start, start_within, Peer};
use std::io::{Read, Write};
use std::sync::{Arc, OnceLock};

#[test]
fn ranges_clamp() {
    use commonty_storage_ffmpeg::serve::range;
    assert_eq!(range(None, 100), Some((0, 100)));
    assert_eq!(range(Some("bytes=0-"), 1 << 40), Some((0, 1 << 40)));
    assert_eq!(range(Some("bytes=10-19"), 100), Some((10, 10)));
    assert_eq!(range(Some("bytes=90-"), 100), Some((90, 10)));
    assert_eq!(range(Some("bytes=-5"), 100), Some((95, 5)));
    assert_eq!(range(Some("bytes=100-"), 100), None);
}

#[test]
fn serves_one_address_to_one_client() {
    let data: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
    let d = data.clone();
    let s = start("127.0.0.1".parse().unwrap(), data.len() as u64, "video/mp4", Arc::new(move |at, len| Ok(d[at as usize..(at + len) as usize].to_vec())), Peer::FirstAddress).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let get = |p: &str, range: &str| {
        let mut c = std::net::TcpStream::connect(host).unwrap();
        write!(c, "GET {p} HTTP/1.1\r\nHost: x\r\nRange: {range}\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap();
        out
    };
    let ok = get(&format!("/{path}"), "bytes=100-199");
    let text = String::from_utf8_lossy(&ok);
    assert!(text.starts_with("HTTP/1.1 206") && text.contains("Content-Range: bytes 100-199/10000"));
    assert_eq!(&ok[ok.len() - 100..], &data[100..200]);
    // a connection it will close, it says it will (ffmpeg 8 reuses it otherwise)
    assert!(text.contains("\r\nConnection: close\r\n"), "{text}");
    assert!(String::from_utf8_lossy(&get("/wrong/v", "bytes=0-1")).starts_with("HTTP/1.1 404"));
    s.stop();
}

// a film in pieces for a TV: every name is under the one random address, and
// another device on the network that has the address is told nothing
#[cfg(target_os = "linux")]
#[test]
fn a_tvs_pieces_go_to_the_tv_alone() {
    use commonty_storage_ffmpeg::serve::{start_names, Body};
    use std::os::fd::FromRawFd;
    let names = Arc::new(|name: &str| matches!(name, "m.m3u8" | "0.m4s").then(|| Body::Whole { kind: "video/mp4", bytes: Arc::new(b"a piece".to_vec()) }));
    let s = start_names("127.0.0.1".parse().unwrap(), "m.m3u8", names).unwrap();
    let (host, path) = s.url.trim_start_matches("http://").split_once('/').unwrap();
    let token = path.strip_suffix("m.m3u8").unwrap();
    let port: u16 = host.rsplit_once(':').unwrap().1.parse().unwrap();
    // asked from an address of this computer's own
    let get = |from: [u8; 4], path: &str| {
        let at = |ip: [u8; 4], port: u16| libc::sockaddr_in { sin_family: libc::AF_INET as u16, sin_port: port.to_be(), sin_addr: libc::in_addr { s_addr: u32::from_ne_bytes(ip) }, sin_zero: [0; 8] };
        let len = std::mem::size_of::<libc::sockaddr_in>() as u32;
        // SAFETY: a socket made here and owned by the TcpStream, and addresses that live through each call
        let mut c = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert!(fd >= 0);
            let c = std::net::TcpStream::from_raw_fd(fd);
            assert_eq!(libc::bind(fd, (&at(from, 0) as *const libc::sockaddr_in).cast(), len), 0);
            assert_eq!(libc::connect(fd, (&at([127, 0, 0, 1], port) as *const libc::sockaddr_in).cast(), len), 0);
            c
        };
        let _ = write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n");
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    };
    let (tv, other) = ([127, 0, 0, 1], [127, 0, 0, 2]);
    assert!(get(tv, path).ends_with("a piece"));
    assert!(get(tv, &format!("{token}0.m4s")).ends_with("a piece"));
    for wrong in ["0.m4s", "wrong/0.m4s", &format!("{token}1.m4s"), &format!("{token}../0.m4s"), token] {
        assert!(get(tv, wrong).starts_with("HTTP/1.1 404"), "{wrong}");
    }
    assert_eq!(get(other, path), "");
    assert_eq!(get(other, &format!("{token}0.m4s")), "");
    s.stop();
    let late = std::net::TcpStream::connect(host).map(|mut c| {
        let _ = write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n");
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).contains("a piece")
    });
    assert!(!late.unwrap_or(false), "stopped, yet it answers");
}

#[test]
fn oversized_and_endless_requests_are_cut_off() {
    let s = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::FirstAddress).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let send = |req: Vec<u8>| {
        let mut c = std::net::TcpStream::connect(host).unwrap();
        let _ = c.write_all(&req);
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    };
    let long = format!("GET /{path}?{} HTTP/1.1\r\n\r\n", "a".repeat(9000));
    assert!(!send(long.into_bytes()).contains("206"));
    let many = format!("GET /{path} HTTP/1.1\r\n{}\r\n", "X-A: b\r\n".repeat(100));
    assert!(!send(many.into_bytes()).contains("206"));
    let big_header = format!("GET /{path} HTTP/1.1\r\nX-A: {}\r\n\r\n", "b".repeat(9000));
    assert!(!send(big_header.into_bytes()).contains("206"));
    // and a fair request still works
    assert!(send(format!("GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").into_bytes()).starts_with("HTTP/1.1 206"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_session_refuses_other_processes() {
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::Process(pid.clone())).unwrap();
    // another process owns the session: a child of this test, which holds
    // none of this test's sockets
    let mut other = std::process::Command::new("sleep").arg("5").spawn().unwrap();
    pid.set(other.id()).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let mut c = std::net::TcpStream::connect(host).unwrap();
    write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    let _ = c.read_to_end(&mut out);
    let _ = other.kill();
    let _ = other.wait();
    assert!(out.is_empty(), "answered a process outside the session");
    // this test's own process is answered
    let pid2 = Arc::new(OnceLock::new());
    let s2 = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::Process(pid2.clone())).unwrap();
    pid2.set(std::process::id()).unwrap();
    let url = s2.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let mut c = std::net::TcpStream::connect(host).unwrap();
    write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    c.read_to_end(&mut out).unwrap();
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 206"));
}

// A film paused: the app's own ffmpeg takes nothing for longer than any other
// reader may, and then gets all the rest. (Hung up on, it went on past what it
// had not read, and the film lacked those pictures)
#[cfg(target_os = "linux")]
#[test]
fn the_apps_own_reader_may_stop_for_long() {
    use std::time::Duration;
    let stands = Duration::from_millis(300);
    let total = 32 << 20;
    let taken = |peer: Peer| {
        let s = start_within("127.0.0.1".parse().unwrap(), total, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), peer, stands).unwrap();
        let (host, path) = s.url.trim_start_matches("http://").split_once('/').unwrap();
        let mut c = std::net::TcpStream::connect(host).unwrap();
        write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
        c.read_exact(&mut [0; 1000]).unwrap();
        std::thread::sleep(stands * 5);
        let mut rest = Vec::new();
        let _ = c.read_to_end(&mut rest); // cut off, for the one that is hung up on
        rest.len() as u64 + 1000
    };
    let mine = Arc::new(OnceLock::new());
    mine.set(std::process::id()).unwrap();
    assert!(taken(Peer::Process(mine)) > total, "its head and all of the film");
    assert!(taken(Peer::FirstAddress) < total, "any other is hung up on: nothing tested");
}

// each box conversion has a user id no other running one has, given back
// when it ends; a session held to a user id answers no other's socket
#[test]
fn conversions_get_user_ids_of_their_own() {
    use commonty_storage_ffmpeg::sandbox::Uids;
    let pool = Arc::new(Uids::parse("61500-61502").unwrap());
    let (a, b, c) = (pool.take().unwrap(), pool.take().unwrap(), pool.take().unwrap());
    let mut ids = vec![a.id, b.id, c.id];
    ids.dedup();
    assert_eq!(ids, [61500, 61501, 61502]);
    assert!(pool.take().is_none(), "never shared");
    drop(b);
    assert_eq!(pool.take().unwrap().id, 61501);
    for bad in ["0-10", "5", "61510-61500", "a-b"] { assert!(Uids::parse(bad).is_none(), "{bad}"); }
}

#[cfg(target_os = "linux")]
#[test]
fn a_uid_session_answers_only_that_uid() {
    let me = unsafe { libc::getuid() };
    for (uid, answered) in [(me, true), (me + 1, false)] {
        let s = start("127.0.0.1".parse().unwrap(), 10, "video/mp4", Arc::new(|_, _| Ok(vec![1; 10])), Peer::Uid(uid)).unwrap();
        let addr = s.url.trim_start_matches("http://").split('/').next().unwrap().to_string();
        let mut c = std::net::TcpStream::connect(&addr).unwrap();
        c.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let path = &s.url[s.url.find(&addr).unwrap() + addr.len()..];
        write!(c, "GET {path} HTTP/1.1\r\nRange: bytes=0-9\r\nConnection: close\r\n\r\n").unwrap();
        let mut got = Vec::new();
        let _ = c.read_to_end(&mut got);
        assert_eq!(got.starts_with(b"HTTP/1.1 206"), answered, "uid {uid}");
    }
}

// what a box conversion's ffmpeg is held to, where this test may change ids
// (as root, as in the box's VM tests): another conversion's user id, so not
// its process, files or memory; no groups; no privilege back
#[cfg(target_os = "linux")]
#[test]
fn a_box_conversion_runs_as_its_own_user() {
    if unsafe { libc::geteuid() } != 0 { eprintln!("not root here: skipped"); return; }
    let out = commonty_storage_ffmpeg::sandbox::as_user("/bin/sh", &["-c".into(), "id -u; id -G; cat /proc/1/environ >/dev/null 2>&1 && echo read || echo refused; grep -E '^Cap(Inh|Prm|Eff|Amb)' /proc/self/status | grep -vc ':\\s*0000000000000000$'".into()], 61555, 61555)
        .output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().collect::<Vec<_>>(), ["61555", "61555", "refused", "0"], "{text}");
}

// ffmpeg never reads a film bare: with nothing to contain it, no command;
// where bubblewrap cannot make its namespaces (stock Ubuntu 24.04), Landlock
// and seccomp hold it: nothing written, nothing read outside the system's
// folders, nothing else executed, and every connect, to any port or host,
// reaches its session on 127.0.0.1 and nothing else
#[cfg(target_os = "linux")]
#[test]
fn without_namespaces_ffmpeg_is_held_by_landlock_or_refused() {
    use commonty_storage_ffmpeg::sandbox::{command_with, Containment, UNSAFE};
    use std::io::{Read, Write};
    assert_eq!(command_with("/bin/sh", &[], None).err().as_deref(), Some(UNSAFE), "never bare");
    let Ok(_) = command_with("/bin/bash", &[], Some(Containment::Landlock)) else {
        eprintln!("no Landlock with ports here: refused, which is the other right answer");
        return;
    };
    let dir = std::env::temp_dir().join(format!("movies-landlock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("secret"), "x").unwrap();
    let session = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (sp, op) = (session.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    std::thread::spawn(move || { for s in session.incoming().flatten() { let _ = (&s).write_all(b"session\n"); } });
    std::thread::spawn(move || { for s in other.incoming().flatten() { let _ = (&s).write_all(b"other\n"); } });
    // the socket it gets does not block, as ffmpeg wants it: a plain `read`
    // gives up when nothing is there yet, one with `-t` waits until the line
    // comes or the other side closes
    let script = format!(r#"r() {{ if ( eval "$1" ) 2>/dev/null; then echo "$2 yes"; else echo "$2 no"; fi; }}
r 'echo x > {d}/written' write
r 'read l < {d}/secret' read
r '/usr/bin/true' exec
reach() {{ ( exec 3<>"/dev/tcp/$2/$3" && read -t 60 -r l <&3 && echo "$1 $l" ) 2>/dev/null || echo "$1 none"; }}
reach other 127.0.0.1 {op}
reach session 127.0.0.1 {sp}
reach far 192.0.2.1 {sp}
reach v6 ::1 {op}
"#, d = dir.display());
    let args = vec!["-c".to_string(), script, "_".into(), format!("http://127.0.0.1:{sp}/token/v")];
    let mut child = command_with("/bin/bash", &args, Some(Containment::Landlock)).unwrap()
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    child.wait().unwrap();
    assert!(!dir.join("written").exists(), "{out}");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(out, "write no\nread no\nexec no\nother session\nsession session\nfar session\nv6 session\n");
}
