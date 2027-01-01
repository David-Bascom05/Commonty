//! Typing into a real X11 window: an Xvfb server of its own, a window of
//! `xev` under the pointer, and what it reports read back. Needs Xvfb,
//! xev and xterm on the path and libX11 and libXtst findable (the Nix check provides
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
    1000 + (std::process::id() % 3000) * 16 + NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// A server and an xev window at 0,0; returns the display name and the xev's lines.
fn rig() -> (String, Kill, Kill, mpsc::Receiver<String>) {
    let name = format!(":{}", display_number());
    let mut server = Kill(Command::new("Xvfb").args([&name, "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("Xvfb on the path (Ubuntu: xvfb)"));
    // `-noreset`: by default the server resets itself when its last client goes (the probe below is one),
    // and a client that comes in that moment is refused: a test that opened its display at once failed 1 in 60
    // a server takes seconds to start when other tests start theirs, and more on a busy builder:
    // wait for it as long as it is alive, and say so when it died
    let end = std::time::Instant::now() + Duration::from_secs(120);
    loop {
        if Typer::open(Some(&name)).is_ok() {
            break;
        }
        if let Ok(Some(status)) = server.0.try_wait() {
            panic!("Xvfb {name} ended at once: {status}");
        }
        assert!(std::time::Instant::now() < end, "Xvfb {name} did not open in two minutes");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut xev = Command::new("stdbuf").args(["-oL", "xev", "-display", &name, "-geometry", "300x300+0+0", "-event", "keyboard", "-event", "mouse"]).env("LC_ALL", "C.UTF-8").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("xev on the path (Ubuntu: x11-utils)");
    let out = xev.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    (name, server, Kill(xev), rx)
}

/// Puts the pointer into xev's window and waits until xev says the pointer came in:
/// from then on the window has the keyboard, and not a moment before.
fn pointer_in(t: &mut Typer, rx: &mpsc::Receiver<String>) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    let mut x = 100;
    while std::time::Instant::now() < end {
        // the window may not be mapped yet: move again until it answers
        t.pointer_to(x, 100);
        x = if x == 100 { 120 } else { 100 };
        let until = std::time::Instant::now() + Duration::from_millis(300);
        while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(line) if line.starts_with("EnterNotify") || line.starts_with("FocusIn") => return,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    panic!("the pointer never entered xev's window");
}

#[test]
fn ascii_text_and_a_return_arrive_in_the_window_under_the_pointer() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).expect("the display opens");
    pointer_in(&mut t, &rx);
    let p = plan("Hello, World 42!\nok", Mode::Clean);
    t.type_plan(&p, &|| true).unwrap();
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
fn the_app_with_the_keyboard_is_named_by_its_class_and_never_by_its_title() {
    // xeyes sets a class (xev sets none): "XEyes", under a pointer that is not focused anywhere
    let name = format!(":{}", display_number());
    let _server = Kill(Command::new("Xvfb").args([&name, "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("Xvfb on the path (Ubuntu: xvfb)"));
    let mut t = None;
    for _ in 0..100 {
        if let Ok(x) = Typer::open(Some(&name)) {
            t = Some(x);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut t = t.expect("the display opens");
    assert_eq!(t.active_app(), None, "nothing under the pointer yet");
    let _eyes = Kill(Command::new("xeyes").args(["-display", &name, "-geometry", "300x300+0+0", "-title", "My secret passwords"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("xeyes on the path (Ubuntu: x11-apps)"));
    let end = std::time::Instant::now() + Duration::from_secs(10);
    let mut got = None;
    while std::time::Instant::now() < end && got.is_none() {
        t.pointer_to(100, 100);
        std::thread::sleep(Duration::from_millis(100));
        got = t.active_app();
        t.pointer_to(120, 100);
    }
    assert_eq!(got.as_deref(), Some("XEyes"));
}

#[test]
fn characters_the_layout_has_no_key_for_are_typed_by_a_key_lent_for_a_moment() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).unwrap();
    pointer_in(&mut t, &rx);
    t.type_plan(&plan("é你😀a", Mode::Clean), &|| true).unwrap();
    // one press for each character, on a key of its own for each that the layout lacks.
    // (What xev says of a lent key's symbol is not asked: it reads the symbol when it gets round to the
    // press, and tells "no symbol" for every other lent key whatever was lent. Real programs follow the
    // mapping news; the lend and the give-back are checked on the server below.)
    let mut keycodes = Vec::new();
    let mut last_press = false;
    while keycodes.len() < 4 {
        let Ok(line) = rx.recv_timeout(Duration::from_secs(5)) else { break };
        if line.starts_with("KeyPress") { last_press = true; continue; }
        if line.starts_with("KeyRelease") { last_press = false; continue; }
        if last_press && line.contains("keycode ") {
            let rest = line.split("keycode ").nth(1).unwrap();
            keycodes.push(rest.split_whitespace().next().unwrap().parse::<u32>().unwrap());
            last_press = false;
        }
    }
    assert_eq!(keycodes.len(), 4, "{keycodes:?}");
    // 'a' is on the layout, the others each on their own lent key
    assert_eq!(keycodes[3], 38);
    let lent = &keycodes[..3];
    assert!(lent[0] != lent[1] && lent[1] != lent[2] && lent[0] != lent[2], "{lent:?}");
    // and every lent key is given back with no symbol
    std::thread::sleep(Duration::from_millis(500));
    for k in lent {
        assert_eq!(t.symbol_of(*k), 0, "key {k} was not given back");
    }
    // a control character is never a key
    assert_eq!(t.type_plan(&[Action::Text("\u{7}".into())], &|| true), Err(Error::NoKey('\u{7}')));
}

#[test]
fn nothing_is_typed_while_ctrl_is_held() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).unwrap();
    // the person's hand, apart from what types
    let mut hand = Typer::open(Some(&name)).unwrap();
    pointer_in(&mut t, &rx);
    assert!(!t.keys_held());
    let plan = [Action::Text("mj".into())];
    // Ctrl+m and Ctrl+j are Return in a terminal
    for key in [0xffe3, 0xffe9, 0xffe1, 0xffeb] {
        hand.hold(key, true).unwrap();
        assert!(t.keys_held(), "{key:#x}");
        assert_eq!(t.type_plan(&plan, &|| true), Err(Error::KeysHeld));
        hand.hold(key, false).unwrap();
        assert!(!t.keys_held(), "{key:#x}");
    }
    t.type_plan(&plan, &|| true).unwrap();
    // the state xev saw with each press of a letter: never one with a modifier
    let (mut state, mut typed) = (String::new(), Vec::new());
    while typed.len() < 2 {
        let line = rx.recv_timeout(Duration::from_secs(5)).expect("both letters arrive");
        if let Some(rest) = line.split("state ").nth(1) {
            state = rest.split(',').next().unwrap().to_string();
        }
        if line.contains("(keysym 0x6d,") || line.contains("(keysym 0x6a,") {
            typed.push(state.clone());
            // its release is told the same way
            while !rx.recv_timeout(Duration::from_secs(5)).unwrap().starts_with("KeyRelease") {}
            while !rx.recv_timeout(Duration::from_secs(5)).unwrap().contains("keysym 0x") {}
        }
    }
    assert_eq!(typed, ["0x0", "0x0"]);
}

#[test]
fn a_lock_in_the_middle_ends_the_typing_at_that_key() {
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).unwrap();
    pointer_in(&mut t, &rx);
    // 你 is on a key lent for the moment; locked before the fourth key
    let asked = std::cell::Cell::new(0);
    let still = || asked.replace(asked.get() + 1) < 3;
    assert_eq!(t.type_plan(&plan(&"a你bcd".repeat(100), Mode::Clean), &still), Err(Error::Stopped));
    let (mut codes, mut press) = (vec![], false);
    while let Ok(line) = rx.recv_timeout(Duration::from_secs(1)) {
        press = line.starts_with("KeyPress") || press && !line.starts_with("KeyRelease");
        if let (true, Some(rest)) = (press, line.split("keycode ").nth(1)) {
            codes.push(rest.split_whitespace().next().unwrap().parse::<u32>().unwrap());
        }
    }
    assert_eq!(codes.len(), 3, "not one key more: {codes:?}");
    assert_eq!((codes[0], codes[2], t.symbol_of(codes[1])), (38, 56, 0), "a, the lent key given back, b");
}

#[test]
fn no_display_is_told_so() {
    assert_eq!(Typer::open(Some(":59999")).err(), Some(Error::NoDisplay));
}

#[test]
fn the_chord_is_grabbed_press_and_release_come_and_other_keys_do_not() {
    use commonty_voice_typex::hotkey::{Edge, Error as HkError, Hotkey};
    let name = format!(":{}", display_number());
    let _server = Kill(Command::new("Xvfb").args([&name, "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("Xvfb on the path (Ubuntu: xvfb)"));
    let mut typer = None;
    for _ in 0..100 {
        if let Ok(t) = Typer::open(Some(&name)) {
            typer = Some(t);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut typer = typer.expect("the display opens");
    assert_eq!(Hotkey::grab(Some(&name), "Space").err(), Some(HkError::NotAChord));
    let mut hk = Hotkey::grab(Some(&name), "Ctrl+Alt+Space").expect("grabbed");
    // Ctrl_L, Alt_L, then Space held 150 ms: a press, then the release
    typer.chord(&[0xffe3, 0xffe9], 0x20, Duration::from_millis(150)).unwrap();
    assert_eq!(hk.next(Duration::from_secs(3)), Some(Edge::Down));
    assert_eq!(hk.next(Duration::from_secs(3)), Some(Edge::Up));
    // the same key without the modifiers is not the chord, nor is another chord
    typer.chord(&[], 0x20, Duration::from_millis(50)).unwrap();
    typer.chord(&[0xffe3], 0x20, Duration::from_millis(50)).unwrap();
    assert_eq!(hk.next(Duration::from_millis(600)), None);
    // again after: it keeps working
    typer.chord(&[0xffe3, 0xffe9], 0x20, Duration::from_millis(50)).unwrap();
    assert_eq!(hk.next(Duration::from_secs(3)), Some(Edge::Down));
    assert_eq!(hk.next(Duration::from_secs(3)), Some(Edge::Up));
}

/// An xterm that has `text` selected, as a mouse would: it takes the selection when it is told so by what runs in it.
fn selects(name: &str, at: &str, text: &str) -> Kill {
    let say = "printf '\\033]52;p;%s\\007' \"$(printf %s \"$0\" | base64 -w0)\"; sleep 60";
    Kill(Command::new("xterm").args(["-display", name, "-geometry", at, "-xrm", "XTerm*allowWindowOps: true", "-xrm", "XTerm*disallowedWindowOps:", "-e", "sh", "-c", say, text]).env("LC_ALL", "C.UTF-8").stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("xterm on the path (Ubuntu: xterm)"))
}

#[test]
fn the_selected_text_is_read_only_from_the_app_that_has_the_keyboard() {
    use commonty_voice::select::{Unread, MOST};
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).expect("the display opens");
    pointer_in(&mut t, &rx);
    assert_eq!(t.selected(), Err(Unread::Nothing), "nothing is selected anywhere yet");
    // reads until it is what is awaited, or ten seconds are over
    let until = |t: &Typer, want: &dyn Fn(&Result<String, Unread>) -> bool| {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let got = t.selected();
            if want(&got) || std::time::Instant::now() > end {
                return got;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    {
        let _term = selects(&name, "30x10+400+0", "it are late, wörld 会");
        t.pointer_to(450, 50);
        assert_eq!(until(&t, &|r| r.is_ok()).as_deref(), Ok("it are late, wörld 会"));
        // the other window has the keyboard now, and the terminal's selection is still there
        pointer_in(&mut t, &rx);
        assert_eq!(t.selected(), Err(Unread::Nothing));
    }
    let _term = selects(&name, "30x10+400+0", &"0123456789".repeat(MOST / 10 + 1));
    t.pointer_to(450, 50);
    assert_eq!(until(&t, &|r| *r != Err(Unread::Nothing)), Err(Unread::TooLong));
}

#[test]
fn a_text_stands_before_the_cursor_until_anything_but_the_shortcut_is_pressed() {
    use commonty_voice_typex::since::Since;
    const CTRL: u64 = 0xffe3;
    const ALT: u64 = 0xffe9;
    let (name, _server, _xev, rx) = rig();
    let mut t = Typer::open(Some(&name)).unwrap();
    pointer_in(&mut t, &rx);
    // the shortcut is held by the app, which hides its events from every other program but not these
    let mut hotkey = commonty_voice_typex::hotkey::Hotkey::grab(Some(&name), "Ctrl+Alt+Space").unwrap();
    let after = |t: &mut Typer| {
        t.type_plan(&plan("One.", Mode::Clean), &|| true).unwrap();
        Since::now(Some(&name), "Ctrl+Alt+Space").expect("this server says it")
    };
    let mut s = after(&mut t);
    assert!(s.untouched());
    t.chord(&[CTRL, ALT], 0x20, Duration::from_millis(700)).unwrap();
    assert!(hotkey.next(Duration::from_secs(2)).is_some());
    assert!(s.untouched(), "the shortcut, held");
    t.pointer_to(130, 100);
    assert!(s.untouched(), "the pointer moved inside the window");
    t.chord(&[], 0x61, Duration::from_millis(20)).unwrap();
    assert!(!s.untouched(), "a letter");
    assert!(!s.untouched(), "and it stays so");
    let mut s = after(&mut t);
    t.chord(&[CTRL], 0x20, Duration::from_millis(20)).unwrap();
    assert!(!s.untouched(), "another shortcut");
    // taken back letter by letter: our own Backspaces are none, a click is
    let s = std::cell::RefCell::new(after(&mut t));
    t.rub_out(4, &|| s.borrow_mut().same_place()).unwrap();
    assert!(s.borrow_mut().same_place());
    let (s, asked) = (std::cell::RefCell::new(after(&mut t)), std::cell::Cell::new(0));
    let mut other = Typer::open(Some(&name)).unwrap();
    let other = std::cell::RefCell::new(&mut other);
    let stopped = t.rub_out(4, &|| {
        asked.set(asked.get() + 1);
        if asked.get() == 3 {
            other.borrow_mut().pointer_to(700, 500);
        }
        s.borrow_mut().same_place()
    });
    assert!(stopped.is_err() && asked.get() == 3, "two letters went, and nothing in the other window");
    pointer_in(&mut t, &rx);
    // nothing is focused here: the window under the pointer has the keyboard
    let mut s = after(&mut t);
    t.pointer_to(700, 500);
    assert!(!s.untouched(), "no window, or another one, has the keyboard");
}
