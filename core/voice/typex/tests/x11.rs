//! Typing into a real X11 window: an Xvfb server of its own, a window of
//! `xev` under the pointer, and what it reports read back. Needs Xvfb and
//! xev on the path and libX11 and libXtst findable (the Nix check provides
//! them; no real screen is ever used).
use commonty_voice::pipeline::Mode;
use commonty_voice::typing::{plan, Action};
use commonty_voice_typex::{Error, Typer};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn display_number() -> u32 {
    // one per test, far from a real session's
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    1000 + (std::process::id() % 5000) * 4 + NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// A server and an xev window at 0,0; returns the display name and the xev's lines.
fn rig() -> (String, Kill, Kill, mpsc::Receiver<String>) {
    let name = format!(":{}", display_number());
    let server = Kill(Command::new("Xvfb").args([&name, "-screen", "0", "800x600x24", "-nolisten", "tcp"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("Xvfb on the path"));
    for _ in 0..100 {
        if Typer::open(Some(&name)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut xev = Command::new("xev").args(["-display", &name, "-geometry", "300x300+0+0", "-event", "keyboard"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("xev on the path");
    let out = xev.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    std::thread::sleep(Duration::from_millis(500));
    (name, server, Kill(xev), rx)
}

#[test]
fn ascii_text_and_a_return_arrive_in_the_window_under_the_pointer() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).expect("the display opens");
    t.pointer_to(100, 100);
    std::thread::sleep(Duration::from_millis(200));
    let p = plan("Hello, World 42!\nok", Mode::Clean);
    t.type_plan(&p).unwrap();
    // KeyPress lines carry the keysym; releases are separate lines and are not counted
    let seen: String = {
        let mut s = String::new();
        let mut presses = 0;
        let mut last_press = false;
        while presses < 19 {
            let Ok(line) = rx.recv_timeout(Duration::from_secs(5)) else { break };
            if line.starts_with("KeyPress") { last_press = true; continue; }
            if line.starts_with("KeyRelease") { last_press = false; continue; }
            if last_press && line.contains("keysym 0x") {
                let rest = line.split("keysym 0x").nth(1).unwrap();
                let code = u32::from_str_radix(rest.split(',').next().unwrap(), 16).unwrap();
                last_press = false;
                match code {
                    0xffe1 | 0xffe2 => continue,
                    0xff0d => s.push('\n'),
                    0x20..=0x7e => s.push(char::from_u32(code).unwrap()),
                    _ => {}
                }
                presses += 1;
            }
        }
        s
    };
    assert_eq!(seen, "Hello, World 42!\nok");
}

#[test]
fn what_has_no_key_is_refused_before_anything_is_typed() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).unwrap();
    t.pointer_to(100, 100);
    let p = vec![Action::Text("ab".into()), Action::Text("你好".into())];
    assert_eq!(t.type_plan(&p), Err(Error::NoKey('你')));
    assert!(rx.recv_timeout(Duration::from_millis(700)).map_or(true, |l| !l.starts_with("KeyPress")), "not even the first part was typed");
}

#[test]
fn no_display_is_told_so() {
    assert_eq!(Typer::open(Some(":59999")).err(), Some(Error::NoDisplay));
}
