//! On Windows itself: who gets to the pipe; and, where the machine is there
//! to be changed (COMMONTY_ADAPTER_REAL=1, as administrator, with wintun.dll
//! beside the program), the service set up, a network carried for every
//! program of the computer, and all of it taken away again
#![cfg(windows)]
use commonty_adapter::place::{DLL, PROGRAM, SERVICE};
use commonty_adapter::pipe::{connect, me, Door};
use commonty_adapter::{carry, is_person};
use std::process::Command;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
use tokio::sync::mpsc;

const ADMINISTRATORS: &str = "S-1-5-32-544";

// Wine, by which this is tried where there is no Windows, keeps neither the
// owner nor the rights of a pipe
fn wine() -> bool {
    use windows::core::s;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    // SAFETY: names that end in 0, of a library that is always there
    unsafe { GetModuleHandleA(s!("ntdll.dll")).is_ok_and(|m| GetProcAddress(m, s!("wine_get_version")).is_some()) }
}

// what an administrator makes may be the group's
async fn mine(name: &str) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    if wine() {
        return ClientOptions::new().open(name);
    }
    match connect(name, &me()?).await {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => connect(name, ADMINISTRATORS).await,
        r => r,
    }
}

#[tokio::test]
async fn the_pipe_is_for_its_people_and_only_the_service_has_its_ends() {
    let who = me().unwrap();
    assert!(is_person(&who), "{who}");
    if wine() {
        eprintln!("skipped: Wine keeps no rights of a pipe");
        return;
    }
    let name = format!(r"\\.\pipe\commonty-adapter-test-{}", std::process::id());
    let mut door = Door::open(&name, &who).unwrap();
    // the name is taken: neither a second service nor another program has it
    assert!(Door::open(&name, &who).is_err());
    let e = ServerOptions::new().create(&name).expect_err("a person makes another end of the pipe");
    assert_eq!(e.raw_os_error(), Some(5), "{e}");
    // nor does one that asks for more than to read and write get in
    assert!(ClientOptions::new().open(&name).is_err());

    let n = name.clone();
    let app = tokio::spawn(async move {
        let mut s = mine(&n).await.unwrap();
        s.write_all(b"ping").await.unwrap();
        let mut b = [0; 4];
        s.read_exact(&mut b).await.unwrap();
        b
    });
    let mut s = door.accept().await.unwrap();
    let mut b = [0; 4];
    s.read_exact(&mut b).await.unwrap();
    s.write_all(&b).await.unwrap();
    assert_eq!(&app.await.unwrap(), b"ping");

    // a pipe that is not the system's is not taken for the service's
    let e = connect(&name, commonty_adapter::pipe::SYSTEM).await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    drop((door, s));

    // one set up for somebody else
    let other = "S-1-5-21-1-2-3-1001".to_string();
    let _door = Door::open(&name, &other).unwrap();
    assert_eq!(mine(&name).await.unwrap_err().raw_os_error(), Some(5));
}

// both ways at once, as a network is used: a pipe opened for one at a time
// would stand still here
#[tokio::test(flavor = "multi_thread")]
async fn packets_go_both_ways_at_once() {
    let name = format!(r"\\.\pipe\commonty-adapter-both-{}", std::process::id());
    let mut door = Door::open(&name, &me().unwrap()).unwrap();
    let app = tokio::spawn(async move { mine(&name).await.unwrap() });
    let (b, a) = (door.accept().await.unwrap(), app.await.unwrap());
    let ((atx, arx), (btx, brx)) = (mpsc::channel(64), mpsc::channel(64));
    let ((agot, mut ga), (bgot, mut gb)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
    tokio::spawn(carry(a, arx, move |p| drop(agot.send(p))));
    tokio::spawn(carry(b, brx, move |p| drop(bgot.send(p))));
    let both = |tx: mpsc::Sender<Vec<u8>>| async move {
        for i in 0..20_000u32 {
            let mut p = vec![7; 1280];
            p[..4].copy_from_slice(&i.to_be_bytes());
            tx.send(p).await.unwrap();
        }
        tx // open until all has come
    };
    let (x, y) = (tokio::spawn(both(atx)), tokio::spawn(both(btx)));
    for i in 0..20_000u32 {
        for g in [&mut ga, &mut gb] {
            let p = tokio::time::timeout(Duration::from_secs(20), g.recv()).await.unwrap().unwrap();
            assert_eq!((p.len(), &p[..4]), (1280, &i.to_be_bytes()[..]));
        }
    }
    drop((x.await, y.await));
}

fn real() -> bool {
    std::env::var_os("COMMONTY_ADAPTER_REAL").is_some_and(|v| v == "1")
}

fn program(args: &[&str]) -> bool {
    Command::new(env!("CARGO_BIN_EXE_commonty-network-setup")).args(args).status().unwrap().success()
}

fn said(cmd: &str, args: &[&str]) -> String {
    let o = Command::new(cmd).args(args).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn there() -> bool {
    std::path::Path::new(r"C:\Program Files\Commonty Network").exists()
}

fn rule() -> bool {
    said("reg", &["query", r"HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig", "/s"]).contains(".internal")
}

// of nobody on this computer
const GONE: &str = "S-1-5-21-1-2-3-1001";

fn parameters() -> String {
    said("reg", &["query", &format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{SERVICE}\Parameters")])
}

// what the build put into the set-up
fn part(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(&std::env::var("COMMONTY_ADAPTER_PARTS").unwrap()).join(name)).unwrap()
}

fn set_up_one() -> Vec<u8> {
    std::fs::read(std::path::Path::new(r"C:\Program Files\Commonty Network").join(PROGRAM)).unwrap()
}

// set up for one person, refused to another, and taken away without a trace.
// Runs wherever there is a service manager
#[test]
fn it_is_set_up_for_one_person_and_taken_away_whole() {
    if !real() {
        eprintln!("skipped: COMMONTY_ADAPTER_REAL is not 1");
        return;
    }
    let who = me().unwrap();
    for no in ["S-1-1-0", "Everyone", "S-1-5-21-1-2-3-4)(A;;GA;;;WD", ""] {
        assert!(!program(&["install", no]), "{no}");
    }
    assert!(!program(&[]) && !program(&["install"]) && !program(&["run", &who]) && !there());
    // one whose account is gone from this computer gives way
    assert!(program(&["install", GONE]) && parameters().contains(GONE));
    assert!(program(&["install", &who]));
    assert!(program(&["install", &who]), "again, as an update does");
    let q = said("reg", &["query", &format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{SERVICE}"), "/v", "ImagePath"]);
    assert!(q.contains(&format!("\"C:\\Program Files\\Commonty Network\\{PROGRAM}\" service")), "{q}");
    assert_eq!(set_up_one(), part(PROGRAM));
    // a second person of the computer neither gets it nor takes it away
    assert!(!program(&["install", GONE]), "it is somebody's");
    assert!(program(&["remove", GONE]) && there());
    let q = parameters();
    assert!(q.contains(&who) && !q.contains(GONE), "{q}");
    let q = said("sc", &["sdshow", SERVICE]);
    assert!(wine() || (q.contains(&who) && !q.contains(GONE)), "{q}");

    replaced_after_the_yes(&who);

    assert!(program(&["remove", &who]));
    assert!(!there() && !rule());
    assert!(program(&["remove", &who]), "nothing left to take away is no fault");
}

// Between the administrator's yes and the set-up's first step, another
// program of the person's puts its own files in the place of ours
fn replaced_after_the_yes(who: &str) {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::*;
    let dir = std::env::temp_dir().join(format!("commonty-setup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (exe, dll) = (dir.join("commonty-network-setup.exe"), dir.join(DLL));
    let ours = std::path::Path::new(env!("CARGO_BIN_EXE_commonty-network-setup"));
    let run = |driver: &[u8]| {
        std::fs::copy(ours, &exe).unwrap();
        let mut line = commonty_adapter::pipe::wide(format!("\"{}\" install {who}", exe.display()));
        let (si, mut pi) = (STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() }, PROCESS_INFORMATION::default());
        // SAFETY: strings that end in 0 and outlive the call; each handle closed once
        unsafe {
            CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_SUSPENDED, None, PCWSTR::null(), &si, &mut pi).unwrap();
            // it runs, and its file is another
            std::fs::rename(&exe, dir.join("moved.exe")).unwrap();
            for (at, b) in [(&exe, &b"another program"[..]), (&dir.join(PROGRAM), b"another service"), (&dll, driver)] {
                std::fs::write(at, b).unwrap();
            }
            ResumeThread(pi.hThread);
            WaitForSingleObject(pi.hProcess, INFINITE);
            let mut code = 1;
            GetExitCodeProcess(pi.hProcess, &mut code).unwrap();
            let _ = (CloseHandle(pi.hThread), CloseHandle(pi.hProcess));
            for f in [&exe, &dir.join("moved.exe")] {
                std::fs::remove_file(f).unwrap();
            }
            code == 0
        }
    };
    let good = std::fs::read(ours.with_file_name(DLL)).unwrap();
    assert!(run(&good));
    assert_eq!(set_up_one(), part(PROGRAM), "the one that was said yes to");
    let mut other = good.clone();
    other[1000] ^= 1;
    assert!(!run(&other), "another driver");
    for f in [PROGRAM, DLL] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }
    std::fs::remove_dir(&dir).unwrap();
}
