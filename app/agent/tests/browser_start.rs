//! Windows' browsers start a host themselves, or Chromium's through the system's
//! shell with a pipe on each side (docs/design/extension.md): a program with a
//! browser's name starts the built command each way, and is answered. This test
//! is that program too, run again under each name. No browser, no registry
#![cfg(windows)]
use commonty_agent::browser::{CHROMIUM_ID, FIREFOX_ID, HOST};
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::{Backend, Question, Reply, Server};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE};
use windows::Win32::System::Threading::{CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW};

const CLI: &str = env!("CARGO_BIN_EXE_commonty-cli");
const WAY: &str = "TEST_BROWSER_WAY";
const COMMAND: &str = "TEST_BROWSER_COMMAND";

// what it was asked to serve, and how often the person was asked
struct App(AtomicUsize, AtomicUsize);

impl Backend for App {
    fn session(&self) -> Option<u64> {
        Some(1)
    }
    fn show_unlock(&self) {}
    // the person's yes to this browser: what no browser started never comes so far
    fn ask(&self, q: &Question) -> bool {
        let of = q.program().path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(["chrome.exe", "msedge.exe", "firefox.exe"].contains(&of.as_str()), "{of}");
        self.1.fetch_add(1, SeqCst);
        true
    }
    fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.0.fetch_add(1, SeqCst);
        Ok(Reply::Json(json!(["made up"])))
    }
}

fn pipe(name: &str, out: bool) -> File {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the name lives through the call; the handle is the file's alone
    unsafe {
        let h = CreateNamedPipeW(PCWSTR(wide.as_ptr()), if out { PIPE_ACCESS_OUTBOUND } else { PIPE_ACCESS_INBOUND }, PIPE_TYPE_BYTE, 1, 65536, 65536, 0, None);
        assert!(!h.is_invalid(), "{name}");
        File::from_raw_handle(h.0)
    }
}

fn opened(p: &File) {
    use std::os::windows::io::AsRawHandle;
    // an error here is one that was opened already
    // SAFETY: the pipe is open
    let _ = unsafe { ConnectNamedPipe(HANDLE(p.as_raw_handle()), None) };
}

// the line as it is: `Command` would put the shell's own path in quotes
fn start(line: &str) {
    let mut line: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let (si, mut pi) = (STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() }, PROCESS_INFORMATION::default());
    // SAFETY: all of them live through the call; both handles are closed
    unsafe {
        CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, PCWSTR::null(), &si, &mut pi).unwrap();
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
}

fn talk(w: &mut dyn Write, r: &mut dyn Read) {
    let ask = json!({ "n": 1, "ask": { "do": "passwords.fits", "origin": "https://shop.example" } }).to_string();
    w.write_all(&(ask.len() as u32).to_ne_bytes()).unwrap();
    w.write_all(ask.as_bytes()).unwrap();
    w.flush().unwrap();
    let mut n = [0; 4];
    r.read_exact(&mut n).unwrap();
    let mut b = vec![0; u32::from_ne_bytes(n) as usize];
    r.read_exact(&mut b).unwrap();
    println!("\nheard {}", String::from_utf8(b).unwrap());
}

/// The browser's side, in a process of its own; nothing in the test run itself
#[test]
fn as_a_browser() {
    let Some(way) = std::env::var(WAY).ok() else { return };
    let command = std::env::var(COMMAND).unwrap();
    let extension = format!("chrome-extension://{CHROMIUM_ID}/");
    if way == "firefox" || way == "itself" {
        let file = std::env::current_dir().unwrap().join(format!("{HOST}.json")).display().to_string();
        let args = if way == "firefox" { [file, FIREFOX_ID.into()] } else { [extension, "--parent-window=0".into()] };
        let mut c = Command::new(command).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        talk(c.stdin.as_mut().unwrap(), c.stdout.as_mut().unwrap());
        drop(c.stdin.take());
        c.wait().unwrap();
        return;
    }
    let token = format!("{:016x}", std::process::id());
    let (to, from) = (format!(r"\\.\pipe\chrome.nativeMessaging.in.{token}"), format!(r"\\.\pipe\chrome.nativeMessaging.out.{token}"));
    let (mut w, mut r) = (pipe(&to, true), pipe(&from, false));
    let more = if way == "more" { "echo more>nul & " } else { "" };
    let shell = format!(r"{}\System32\cmd.exe", std::env::var("SystemRoot").unwrap());
    start(&format!(r#"{shell} /d /s /c "{more}"{command}" {extension} --parent-window=0" < {to} > {from}"#));
    opened(&w);
    opened(&r);
    talk(&mut w, &mut r);
}

#[test]
fn a_browsers_own_start_is_answered_and_no_other() {
    // by its long name, as the app's own folder is; with a space, as people's are
    let tmp = tempfile::Builder::new().prefix("Ana M ").tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().display().to_string();
    let dir = PathBuf::from(dir.strip_prefix(r"\\?\").unwrap_or(&dir));
    let command = dir.join("commonty.exe");
    std::fs::copy(CLI, &command).unwrap();
    peer::init_known(Known::system().with([command.clone()]));
    let app = Arc::new(App(AtomicUsize::new(0), AtomicUsize::new(0)));
    let address = PathBuf::from(format!(r"\\.\pipe\commonty-browser-start-{}", std::process::id()));
    let server = Server::start(app.clone(), Listener::bind(&address).unwrap(), &dir.join("in"));
    let heard = |name: &str, way: &str| -> Value {
        let exe = dir.join(name);
        if !exe.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        let o = Command::new(&exe).args(["--exact", "as_a_browser", "--nocapture"]).current_dir(&dir).env(WAY, way).env(COMMAND, &command).env("COMMONTY_AGENT", &address).output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        let line = out.lines().find_map(|l| l.strip_prefix("heard ")).unwrap_or_else(|| panic!("{name} {way}: {out}{}", String::from_utf8_lossy(&o.stderr)));
        serde_json::from_str(line).unwrap()
    };
    for (name, way) in [("chrome.exe", "shell"), ("msedge.exe", "shell"), ("chrome.exe", "itself"), ("firefox.exe", "firefox")] {
        let before = app.0.load(SeqCst);
        let v = heard(name, way);
        assert_eq!(v["ok"], json!(["made up"]), "{name} {way}: {v}");
        assert_eq!(app.0.load(SeqCst), before + 1);
    }
    let served = (app.0.load(SeqCst), app.1.load(SeqCst));
    // a shell with more to do, and a program that is no browser
    for (name, way) in [("chrome.exe", "more"), ("other.exe", "shell"), ("other.exe", "itself"), ("other.exe", "firefox")] {
        let v = heard(name, way);
        assert!(v["ok"].is_null() && v["error"].is_string(), "{name} {way}: {v}");
    }
    assert_eq!((app.0.load(SeqCst), app.1.load(SeqCst)), served, "neither the app nor the person was asked");
    server.stop();
}
