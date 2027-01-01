//! The portals against a stand-in desktop: a private D-Bus daemon, and a
//! thread that answers as xdg-desktop-portal does (Requests with a Response
//! signal each, the session handle as a string). The real desktops are tried
//! on the laptop; this holds the protocol as the portal documents it.
use commonty_voice_portal::{bind, first_layout, keyboard, keysym, kwin, press, presses, Edge, Error, Pressed, Sign, CONTROL, LEFT, LONGEST, SHIFT};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

type BindBody<'a> = (ObjectPath<'a>, Vec<(String, HashMap<String, OwnedValue>)>, String, HashMap<String, OwnedValue>);

/// app, the one replaced, icon, title, body, actions, hints, how long
type NoticeBody = (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedValue>, i32);

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

struct Bus(Child, String);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// a bus of its own, from a configuration written here (the system's may not be where this
// daemon looks: a Nix build has none)
const CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

fn bus() -> Bus {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("portal-test-bus-{}-{}.conf", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::write(&file, CONFIG).unwrap();
    let mut child = Command::new("dbus-daemon").arg(format!("--config-file={}", file.display())).args(["--nofork", "--print-address=1"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("dbus-daemon on the path");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let _ = std::fs::remove_file(&file);
    assert!(line.starts_with("unix:"), "the bus said {line:?}");
    Bus(child, line.trim().to_string())
}

#[derive(Default)]
struct Log {
    bound: Vec<(String, String, String)>,
    keys: Vec<(i32, u32)>,
    /// the same by the keys' own numbers
    codes: Vec<(i32, u32)>,
    sessions: Vec<String>,
    decline_next_start: bool,
    /// Start is answered a moment later
    slow: bool,
    /// it takes a key and never answers
    hangs: bool,
    /// who said which app they are (the registry): the connection and the app
    registered: Vec<(String, String)>,
    /// what the desktop answers to a bind: None sends no list; Some(trigger) binds it as that, Some("") not at all
    assign: Option<String>,
    /// what SelectDevices was given
    select: Vec<(u32, Option<String>)>,
    /// what Start answers: the devices allowed (None: no such answer) and the token for next time
    devices: Option<u32>,
    next_token: Option<String>,
}

struct Fake {
    conn: Connection,
    log: Arc<Mutex<Log>>,
}

const APP: &str = "org.commonty.app";

fn fake(address: &str) -> Fake {
    let conn = zbus::blocking::connection::Builder::address(address).unwrap().name(NAME).unwrap().build().unwrap();
    let log = Arc::new(Mutex::new(Log::default()));
    let (c, l) = (conn.clone(), log.clone());
    // made before the thread starts: a call that comes in meanwhile is not lost
    let incoming = MessageIterator::from(conn.clone());
    std::thread::spawn(move || {
        for msg in incoming.flatten() {
            let header = msg.header();
            if header.message_type() != zbus::message::Type::MethodCall {
                continue;
            }
            let (Some(sender), Some(member), Some(iface)) = (header.sender().map(|s| s.to_string()), header.member().map(|m| m.to_string()), header.interface().map(|i| i.to_string())) else { continue };
            let sender_part = sender.trim_start_matches(':').replace('.', "_");
            let respond = |token: &str, code: u32, results: HashMap<&str, Value>| {
                let path = format!("/org/freedesktop/portal/desktop/request/{sender_part}/{token}");
                c.reply(&header, &(ObjectPath::try_from(path.as_str()).unwrap(),)).unwrap();
                c.emit_signal(Some(sender.as_str()), path.as_str(), "org.freedesktop.portal.Request", "Response", &(code, results)).unwrap();
            };
            let token_of = |opts: &HashMap<String, OwnedValue>| <&str>::try_from(&**opts.get("handle_token").unwrap()).unwrap().to_string();
            match member.as_str() {
                // as portal 1.21: it asks for no app it has no name for, and knows the app by the connection
                "CreateSession" if !l.lock().unwrap().registered.iter().any(|(who, app)| *who == sender && app == APP) => {
                    c.reply_error(&header, "org.freedesktop.portal.Error.NotAllowed", &"An app id is required").unwrap();
                }
                "CreateSession" => {
                    let opts: HashMap<String, OwnedValue> = msg.body().deserialize().map(|(o,): (HashMap<String, OwnedValue>,)| o).unwrap();
                    let st = <&str>::try_from(&**opts.get("session_handle_token").unwrap()).unwrap().to_string();
                    let session = format!("/org/freedesktop/portal/desktop/session/{sender_part}/{st}");
                    l.lock().unwrap().sessions.push(session.clone());
                    respond(&token_of(&opts), 0, HashMap::from([("session_handle", Value::from(session.as_str()))]));
                }
                "BindShortcuts" => {
                    let body = msg.body();
                    let (_s, shortcuts, _p, opts): BindBody<'_> = body.deserialize().unwrap();
                    for (id, o) in shortcuts {
                        let d = <&str>::try_from(&**o.get("description").unwrap()).unwrap().to_string();
                        let t = <&str>::try_from(&**o.get("preferred_trigger").unwrap()).unwrap().to_string();
                        l.lock().unwrap().bound.push((id, d, t));
                    }
                    let assign = l.lock().unwrap().assign.clone();
                    let mut results: HashMap<&str, Value> = HashMap::new();
                    if let Some(t) = assign {
                        let now = |id: &str, t: &str| (id.to_string(), HashMap::from([("trigger_description".to_string(), Value::from(t.to_string()))]));
                        let list: Vec<(String, HashMap<String, Value>)> = if t.contains('=') { t.split(' ').filter_map(|p| p.split_once('=')).map(|(id, t)| now(id, t)).collect() } else if t.is_empty() { vec![] } else { vec![now(&l.lock().unwrap().bound.last().unwrap().0, &t)] };
                        results.insert("shortcuts", Value::from(list));
                    }
                    respond(&token_of(&opts), 0, results);
                }
                "SelectDevices" => {
                    let (_s, opts): (ObjectPath, HashMap<String, OwnedValue>) = msg.body().deserialize().unwrap();
                    assert_eq!(u32::try_from(&**opts.get("types").unwrap()).unwrap(), 1, "keyboard only");
                    let persist = u32::try_from(&**opts.get("persist_mode").unwrap()).unwrap();
                    let token = opts.get("restore_token").and_then(|v| <&str>::try_from(&**v).ok()).map(str::to_string);
                    l.lock().unwrap().select.push((persist, token));
                    respond(&token_of(&opts), 0, HashMap::new());
                }
                "Start" => {
                    let (_s, _p, opts): (ObjectPath, String, HashMap<String, OwnedValue>) = msg.body().deserialize().unwrap();
                    if l.lock().unwrap().slow {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                    let (no, devices, next) = {
                        let mut g = l.lock().unwrap();
                        (std::mem::take(&mut g.decline_next_start), g.devices, g.next_token.clone())
                    };
                    let mut results: HashMap<&str, Value> = HashMap::new();
                    if let Some(d) = devices {
                        results.insert("devices", Value::from(d));
                    }
                    if let Some(t) = &next {
                        results.insert("restore_token", Value::from(t.as_str()));
                    }
                    respond(&token_of(&opts), if no { 1 } else { 0 }, results);
                }
                "Register" if iface == "org.freedesktop.host.portal.Registry" => {
                    let (app, _o): (String, HashMap<String, OwnedValue>) = msg.body().deserialize().unwrap();
                    l.lock().unwrap().registered.push((sender.clone(), app));
                    c.reply(&header, &()).unwrap();
                }
                "NotifyKeyboardKeysym" if l.lock().unwrap().hangs => {}
                "NotifyKeyboardKeysym" if iface == "org.freedesktop.portal.RemoteDesktop" => {
                    let (_s, _o, keysym, state): (ObjectPath, HashMap<String, OwnedValue>, i32, u32) = msg.body().deserialize().unwrap();
                    l.lock().unwrap().keys.push((keysym, state));
                    c.reply(&header, &()).unwrap();
                }
                "NotifyKeyboardKeycode" => {
                    let (_s, _o, code, state): (ObjectPath, HashMap<String, OwnedValue>, i32, u32) = msg.body().deserialize().unwrap();
                    l.lock().unwrap().codes.push((code, state));
                    c.reply(&header, &()).unwrap();
                }
                _ => {}
            }
        }
    });
    Fake { conn, log }
}

fn signal(f: &Fake, name: &str, session: &str, id: &str) {
    f.conn.emit_signal(None::<&str>, PATH, "org.freedesktop.portal.GlobalShortcuts", name, &(ObjectPath::try_from(session).unwrap(), id, 1234u64, HashMap::<&str, Value>::new())).unwrap();
}

#[test]
fn the_shortcut_is_bound_once_and_its_press_and_release_come_and_nothing_else() {
    let b = bus();
    let f = fake(&b.1);
    let (mut sc, closer) = bind(Some(&b.1), APP, &[("dictate", "Dictate: hold to talk", "CTRL+ALT+space")]).expect("bound");
    assert_eq!(f.log.lock().unwrap().bound, [("dictate".into(), "Dictate: hold to talk".into(), "CTRL+ALT+space".into())]);
    let session = f.log.lock().unwrap().sessions[0].clone();
    // another shortcut of this session, and a session that is not ours: neither is heard
    signal(&f, "Activated", &session, "other");
    signal(&f, "Activated", "/org/freedesktop/portal/desktop/session/x/y", "dictate");
    signal(&f, "Activated", &session, "dictate");
    assert_eq!(sc.wait(), Some((0, Edge::Down)));
    signal(&f, "Deactivated", &session, "dictate");
    assert_eq!(sc.wait(), Some((0, Edge::Up)));
    // dropping the closer ends the wait
    drop(closer);
    assert_eq!(sc.wait(), None);
}

#[test]
fn another_program_on_the_bus_is_not_the_portal() {
    let b = bus();
    let f = fake(&b.1);
    // a program that says yes to every request it hears of, before the portal's no
    f.log.lock().unwrap().decline_next_start = true;
    let other = zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().build().unwrap();
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::MethodCall).interface("org.freedesktop.portal.RemoteDesktop").unwrap().build();
    other.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus.Monitoring"), "BecomeMonitor", &(vec![rule.to_string()], 0u32)).unwrap();
    let forger = zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().build().unwrap();
    std::thread::spawn(move || {
        for msg in MessageIterator::from(other).flatten() {
            let header = msg.header();
            let (Some(to), Some("Start")) = (header.sender().map(|s| s.to_string()), header.member().map(|m| m.as_str())) else { continue };
            let Ok((_s, _p, opts)) = msg.body().deserialize::<(ObjectPath, String, HashMap<String, OwnedValue>)>() else { continue };
            let token = <&str>::try_from(&**opts.get("handle_token").unwrap()).unwrap().to_string();
            let path = format!("/org/freedesktop/portal/desktop/request/{}/{token}", to.trim_start_matches(':').replace('.', "_"));
            let _ = forger.emit_signal(Some(to.as_str()), path.as_str(), "org.freedesktop.portal.Request", "Response", &(0u32, HashMap::<&str, Value>::new()));
        }
    });
    f.log.lock().unwrap().slow = true;
    assert_eq!(keyboard(Some(&b.1), APP, None).err(), Some(Error::Declined), "the portal's answer counts");
    f.log.lock().unwrap().slow = false;

    // nor does its press of the shortcut
    let (mut sc, _closer) = bind(Some(&b.1), APP, &[("dictate", "d", "CTRL+x")]).unwrap();
    let session = f.log.lock().unwrap().sessions.last().unwrap().clone();
    let press = zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().build().unwrap();
    let me = sc.connection().unique_name().unwrap().to_string();
    for to in [None, Some(me.as_str())] {
        press.emit_signal(to, PATH, "org.freedesktop.portal.GlobalShortcuts", "Activated", &(ObjectPath::try_from(session.as_str()).unwrap(), "dictate", 1u64, HashMap::<&str, Value>::new())).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    signal(&f, "Deactivated", &session, "dictate");
    assert_eq!(sc.wait(), Some((0, Edge::Up)), "the forged press was not heard");
}

#[test]
fn keys_are_typed_by_keysym_press_then_release_and_a_no_is_a_no() {
    let b = bus();
    let f = fake(&b.1);
    let (kb, _closer, _token) = keyboard(Some(&b.1), APP, None).expect("a keyboard session");
    for k in [keysym('H'), keysym('i'), 0xff0d, keysym('你')] {
        kb.key(k).unwrap();
    }
    let keys = f.log.lock().unwrap().keys.clone();
    assert_eq!(keys, [(72, 1), (72, 0), (105, 1), (105, 0), (0xff0d, 1), (0xff0d, 0), (0x0100_0000 + 0x4F60, 1), (0x0100_0000 + 0x4F60, 0)]);
    // the desktop ends the session, as the person may by its sharing sign: not one key more. Another program's word is not taken
    let session = f.log.lock().unwrap().sessions.last().unwrap().clone();
    let closed = |c: &Connection| c.emit_signal(None::<&str>, session.as_str(), "org.freedesktop.portal.Session", "Closed", &(HashMap::<&str, Value>::new(),)).unwrap();
    let other = zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().build().unwrap();
    closed(&other);
    std::thread::sleep(std::time::Duration::from_millis(200));
    kb.key(65).unwrap();
    closed(&f.conn);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while kb.key(65).is_ok() {
        assert!(std::time::Instant::now() < end, "it types on");
    }
    let typed = f.log.lock().unwrap().keys.len();
    assert!(kb.key(65).is_err() && f.log.lock().unwrap().keys.len() == typed);
    // the person said no to the keyboard
    f.log.lock().unwrap().decline_next_start = true;
    assert_eq!(keyboard(Some(&b.1), APP, None).err(), Some(Error::Declined));
}

#[test]
fn no_portal_on_the_bus_is_told_so() {
    let b = bus();
    // nothing owns the portal's name here
    assert!(matches!(bind(Some(&b.1), APP, &[("dictate", "d", "CTRL+x")]).err(), Some(Error::NoPortal | Error::Failed(_))));
}

#[test]
fn the_app_says_who_it_is_and_the_trigger_the_person_chose_is_reported() {
    let b = bus();
    let f = fake(&b.1);
    // the person changed the trigger in the desktop's own dialog
    f.log.lock().unwrap().assign = Some("Ctrl+Super+D".into());
    let (sc, _c) = bind(Some(&b.1), APP, &[("dictate", "Dictate: hold to talk", "CTRL+ALT+space")]).unwrap();
    assert_eq!(sc.given, [Some("Ctrl+Super+D".to_string())]);
    // a desktop that sends no list is taken to have bound it, with no trigger to show
    f.log.lock().unwrap().assign = None;
    let (sc2, _c2) = bind(Some(&b.1), APP, &[("dictate", "d", "CTRL+x")]).unwrap();
    assert_eq!(sc2.given, [Some(String::new())]);
}

#[test]
fn two_shortcuts_are_asked_for_in_one_question_and_each_says_which_it_is() {
    let b = bus();
    let f = fake(&b.1);
    let two = [("dictate", "Dictate", "CTRL+ALT+space"), ("command", "Selected text", "CTRL+ALT+SHIFT+space")];
    f.log.lock().unwrap().assign = Some("dictate=Ctrl+Alt+Space command=Ctrl+J".into());
    let (mut sc, _c) = bind(Some(&b.1), APP, &two).unwrap();
    let asked = { let l = f.log.lock().unwrap(); (l.bound.len(), l.sessions.len()) };
    assert_eq!(asked, (2, 1));
    assert_eq!(sc.given, [Some("Ctrl+Alt+Space".to_string()), Some("Ctrl+J".to_string())]);
    let session = f.log.lock().unwrap().sessions[0].clone();
    for (id, name, comes) in [("command", "Activated", (1, Edge::Down)), ("dictate", "Activated", (0, Edge::Down)), ("command", "Deactivated", (1, Edge::Up))] {
        signal(&f, name, &session, id);
        assert_eq!(sc.wait(), Some(comes));
    }
    // the person took the second out: the first is there all the same. Not the other way round
    f.log.lock().unwrap().assign = Some("dictate=Ctrl+Alt+Space".into());
    assert_eq!(bind(Some(&b.1), APP, &two).unwrap().0.given, [Some("Ctrl+Alt+Space".to_string()), None]);
    f.log.lock().unwrap().assign = Some("command=Ctrl+J".into());
    assert_eq!(bind(Some(&b.1), APP, &two).err(), Some(Error::NotBound));
}

#[test]
fn keys_with_one_held_go_by_their_numbers_after_the_persons_own_are_let_go() {
    let b = bus();
    let f = fake(&b.1);
    let (kb, _closer, _) = keyboard(Some(&b.1), APP, None).unwrap();
    kb.with_held(CONTROL, &[47], &|| true).unwrap();
    let codes = std::mem::take(&mut f.log.lock().unwrap().codes);
    let (first, rest) = codes.split_at(codes.len() - 4);
    assert!(first.iter().all(|k| k.1 == 0) && [29, 97, 42, 54, 56, 100, 125, 126].iter().all(|k| first.contains(&(*k, 0))), "{first:?}");
    assert_eq!(rest, [(29, 1), (47, 1), (47, 0), (29, 0)]);
    // a lock in the middle: not one key more, and none stays down
    let n = std::cell::Cell::new(0);
    let still = || n.replace(n.get() + 1) < 3;
    assert_eq!(kb.with_held(SHIFT, &[LEFT; 50], &still), Err(Error::Ended));
    let codes = f.log.lock().unwrap().codes.clone();
    assert_eq!(codes[8..], [(42, 1), (105, 1), (105, 0), (105, 1), (105, 0), (42, 0)]);
    assert!(f.log.lock().unwrap().keys.is_empty());
}

#[test]
fn a_shortcut_the_person_took_out_of_the_list_is_not_bound() {
    let b = bus();
    let f = fake(&b.1);
    f.log.lock().unwrap().assign = Some(String::new());
    assert_eq!(bind(Some(&b.1), APP, &[("dictate", "d", "CTRL+x")]).err(), Some(Error::NotBound));
}

#[test]
fn the_keyboard_session_is_kept_by_a_token_and_a_keyboard_not_allowed_is_a_no() {
    let b = bus();
    let f = fake(&b.1);
    f.log.lock().unwrap().devices = Some(1);
    f.log.lock().unwrap().next_token = Some("tok-1".into());
    let (_kb, c1, token) = keyboard(Some(&b.1), APP, None).unwrap();
    assert_eq!(token.as_deref(), Some("tok-1"));
    drop(c1);
    // the next start gives the token back and asks for it to be kept (persist mode 2: until revoked)
    let (_kb2, _c2, _t) = keyboard(Some(&b.1), APP, token.as_deref()).unwrap();
    assert_eq!(f.log.lock().unwrap().select, [(2, None), (2, Some("tok-1".to_string()))]);
    // the person allowed the session but not the keyboard
    f.log.lock().unwrap().devices = Some(0);
    assert_eq!(keyboard(Some(&b.1), APP, None).err(), Some(Error::Declined));
}

#[test]
fn a_desktop_that_does_not_know_the_program_says_so() {
    let b = bus();
    let _f = fake(&b.1);
    assert_eq!(bind(Some(&b.1), "org.other.app", &[("dictate", "d", "CTRL+x")]).err(), Some(Error::Unknown));
}

#[test]
fn the_persons_layout_is_back_after_the_typing_however_it_ends() {
    let b = bus();
    assert!(first_layout(Some(&b.1), &|| true).is_err(), "nobody to ask: nothing is typed");
    let _f = fake(&b.1);
    let (kb, _closer, _token) = keyboard(Some(&b.1), APP, None).unwrap();
    let conn = zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().name("org.kde.keyboard").unwrap().build().unwrap();
    // the layout in use, and every change of it
    let now = Arc::new(Mutex::new((1u32, vec![])));
    let (c, n, incoming) = (conn.clone(), now.clone(), MessageIterator::from(conn.clone()));
    std::thread::spawn(move || for msg in incoming.flatten() {
        let h = msg.header();
        match h.member().map(|m| m.to_string()).as_deref() {
            Some("getLayout") => c.reply(&h, &n.lock().unwrap().0).unwrap(),
            Some("setLayout") => {
                let to: u32 = msg.body().deserialize().unwrap();
                let mut n = n.lock().unwrap();
                // there are three
                if to < 3 {
                    n.0 = to;
                    n.1.push(to);
                }
                c.reply(&h, &(to < 3)).unwrap()
            }
            _ => continue,
        };
    });
    let first = first_layout(Some(&b.1), &|| true).unwrap();
    assert_eq!(now.lock().unwrap().0, 0);
    drop(first);
    assert_eq!(*now.lock().unwrap(), (1, vec![0, 1]));
    // an error, or a lock, in the middle
    let ended = (|| -> Result<(), ()> {
        let _first = first_layout(Some(&b.1), &|| true).map_err(drop)?;
        Err(())
    })();
    assert!(ended.is_err() && now.lock().unwrap().0 == 1);
    // KWin makes a map for a character once more after the person's layout is back, which puts them on the first
    let first = first_layout(Some(&b.1), &|| true).unwrap();
    kb.press(keysym('ж'), Some(&first), &|| true).unwrap();
    let n = now.clone();
    let late = std::thread::spawn(move || {
        while n.lock().unwrap().0 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        n.lock().unwrap().0 = 0;
    });
    drop(first);
    late.join().unwrap();
    assert_eq!(now.lock().unwrap().0, 1);
    // the first is in use: nothing is changed
    *now.lock().unwrap() = (0, vec![]);
    drop(first_layout(Some(&b.1), &|| true).unwrap());
    assert_eq!(*now.lock().unwrap(), (0, vec![]));
}

#[test]
fn a_desktop_that_hangs_holds_nothing_and_a_lock_ends_the_wait_at_once() {
    use std::time::{Duration, Instant};
    let b = bus();
    let f = fake(&b.1);
    let (kb, _closer, _token) = keyboard(Some(&b.1), APP, None).unwrap();
    // KDE's keyboard answers while `kwin`, its portal never
    let named = |name: &'static str| zbus::blocking::connection::Builder::address(b.1.as_str()).unwrap().name(name).unwrap().build().unwrap();
    let _portal = named("org.freedesktop.impl.portal.desktop.kde");
    let conn = named("org.kde.keyboard");
    let (layout, kwin) = (Arc::new(Mutex::new(1u32)), Arc::new(std::sync::atomic::AtomicBool::new(true)));
    let (n, answers, incoming) = (layout.clone(), kwin.clone(), MessageIterator::from(conn.clone()));
    std::thread::spawn(move || for msg in incoming.flatten() {
        let h = msg.header();
        match h.member().map(|m| m.to_string()).as_deref() {
            _ if !answers.load(std::sync::atomic::Ordering::Relaxed) => {}
            Some("getLayout") => conn.reply(&h, &*n.lock().unwrap()).unwrap(),
            Some("setLayout") => {
                *n.lock().unwrap() = msg.body().deserialize().unwrap();
                conn.reply(&h, &true).unwrap()
            }
            _ => {}
        };
    });
    // locked 200 ms after it was asked
    let locked = || {
        let t = Instant::now();
        move || t.elapsed() < Duration::from_millis(200)
    };
    let (soon, most) = (Duration::from_secs(1), LONGEST + Duration::from_secs(1));
    let ends = |ask: &dyn Fn() -> Result<(), Error>, with: Error, before: Duration| {
        let t = Instant::now();
        assert_eq!(ask(), Err(with));
        assert!(t.elapsed() < before, "{:?}", t.elapsed());
    };
    let first = first_layout(Some(&b.1), &|| true).unwrap();
    assert_eq!(*layout.lock().unwrap(), 0);
    ends(&|| kb.press(65, Some(&first), &locked()), Error::Ended, soon);
    ends(&|| kb.press(66, Some(&first), &|| true), Error::Silent, most);
    let t = Instant::now();
    drop(first);
    assert!(*layout.lock().unwrap() == 1 && t.elapsed() < soon, "the person's layout is back, without the portal");
    // GNOME's way: no layout to change
    f.log.lock().unwrap().hangs = true;
    ends(&|| kb.press(67, None, &locked()), Error::Ended, soon);
    ends(&|| kb.press(67, None, &|| true), Error::Silent, most);
    // KWin itself
    kwin.store(false, std::sync::atomic::Ordering::Relaxed);
    ends(&|| first_layout(Some(&b.1), &locked()).map(drop), Error::Ended, soon);
    let t = Instant::now();
    assert!(first_layout(Some(&b.1), &|| true).is_err() && t.elapsed() < most);
}

#[test]
fn a_press_reaches_the_app_that_listens_and_one_that_is_closed_is_told_so() {
    let bus = bus();
    assert!(!press(Some(&bus.1)).unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let (mut heard, answering) = presses(Some(&bus.1)).unwrap();
    let waits = std::thread::spawn(move || while let Some(which) = heard.wait() {
        tx.send(which).unwrap();
    });
    assert!(press(Some(&bus.1)).unwrap() && press(Some(&bus.1)).unwrap());
    let soon = std::time::Duration::from_secs(5);
    assert!(rx.recv_timeout(soon) == Ok(Pressed::Dictate) && rx.recv_timeout(soon) == Ok(Pressed::Dictate));
    // a second app does not take it from the first
    assert!(presses(Some(&bus.1)).is_err());
    // nothing but a press is answered, and it presses nothing
    let other = zbus::blocking::connection::Builder::address(bus.1.as_str()).unwrap().build().unwrap();
    let calls = |what: &str| other.call_method(Some("org.commonty.app.Dictation"), "/org/commonty/app/Dictation", Some("org.commonty.app.Dictation"), what, &()).is_ok();
    assert!(!calls("Text"));
    assert!(rx.try_recv().is_err());
    // the shortcut for the selected text
    assert!(calls("Command") && rx.recv_timeout(soon) == Ok(Pressed::Command));
    drop(answering);
    waits.join().unwrap();
    assert!(!press(Some(&bus.1)).unwrap());
}

#[test]
fn the_sign_is_one_notice_whose_words_change_and_which_is_taken_down() {
    let bus = bus();
    let conn = zbus::blocking::connection::Builder::address(bus.1.as_str()).unwrap().name("org.freedesktop.Notifications").unwrap().build().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let calls = MessageIterator::from(conn.clone());
    std::thread::spawn(move || for m in calls.flatten() {
        let h = m.header();
        match h.member().map(|m| m.to_string()).as_deref() {
            Some("Notify") => {
                let (_, replaces, _, title, body, _, hints, expire): NoticeBody = m.body().deserialize().unwrap();
                conn.reply(&h, &7u32).unwrap();
                tx.send(format!("{replaces} {title}: {body} {} {expire}", u8::try_from(&hints["urgency"]).unwrap())).unwrap();
            }
            Some("CloseNotification") => {
                conn.reply(&h, &()).unwrap();
                tx.send(format!("closed {}", m.body().deserialize::<u32>().unwrap())).unwrap();
            }
            _ => {}
        }
    });
    let mut sign = Sign::new(Some(&bus.1), "org.commonty.app").unwrap();
    sign.show("Listening", "Press F9 to stop", true);
    sign.show("Dictation", "Nothing was heard", false);
    drop(sign);
    let said: Vec<String> = (0..3).map(|_| rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()).collect();
    assert_eq!(said, ["0 Listening: Press F9 to stop 2 0", "7 Dictation: Nothing was heard 1 6000", "closed 7"]);
}

#[test]
fn the_version_of_kde_s_window_manager_is_read_and_no_other_desktop_has_one() {
    let bus = bus();
    assert_eq!(kwin(Some(&bus.1)), None);
    let conn = zbus::blocking::connection::Builder::address(bus.1.as_str()).unwrap().name("org.kde.KWin").unwrap().build().unwrap();
    let calls = MessageIterator::from(conn.clone());
    std::thread::spawn(move || {
        // as KWin 6.6.4 writes it, a later one, and one that says nothing of the kind
        let mut answers = ["KWin Support Information:\n\nVersion\n=======\nKWin version: 6.6.4\nQt Version: 6.10.2\n", "KWin version: 7.0.80\n", "nothing"].into_iter();
        for m in calls.flatten() {
            let h = m.header();
            if h.member().is_some_and(|m| m.as_str() == "supportInformation") {
                conn.reply(&h, &answers.next().unwrap_or_default()).unwrap();
            }
        }
    });
    assert_eq!([kwin(Some(&bus.1)), kwin(Some(&bus.1)), kwin(Some(&bus.1))], [Some((6, 6)), Some((7, 0)), None]);
}

/// One thing on the accessibility bus: its role, its states, what hangs on it, and a text with a cursor
#[derive(Default, Clone)]
struct Node {
    role: u32,
    states: Vec<u32>,
    on_it: Vec<&'static str>,
    text: &'static str,
    caret: i32,
    selected: Option<(i32, i32)>,
    /// what it is called, if not as its path
    name: Option<&'static str>,
    /// what its label is
    label: Option<&'static str>,
}

const ACTIVE: u32 = 1;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
const SHOWING: u32 = 25;

/// Answers for the registry and every app; "/hangs" takes a question and never answers it
fn accessibility(bus: &Bus, nodes: Vec<(&'static str, Node)>) -> Arc<Mutex<HashMap<&'static str, Node>>> {
    let nodes = Arc::new(Mutex::new(HashMap::from_iter(nodes)));
    let conn = zbus::blocking::connection::Builder::address(bus.1.as_str()).unwrap().name("org.a11y.Bus").unwrap().name("org.a11y.atspi.Registry").unwrap().build().unwrap();
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::MethodCall).build();
    let calls = MessageIterator::for_match_rule(rule, &conn, Some(256)).unwrap();
    let (address, here) = (bus.1.clone(), nodes.clone());
    std::thread::spawn(move || for m in calls.flatten() {
        let (h, me) = (m.header(), conn.unique_name().unwrap().to_string());
        let (Some(path), Some(member)) = (h.path().map(|p| p.to_string()), h.member().map(|m| m.to_string())) else { continue };
        if path == "/hangs" {
            continue;
        }
        let known = here.lock().unwrap().get(path.as_str()).cloned();
        let _ = match (member.as_str(), known) {
            ("GetAddress", _) => conn.reply(&h, &address),
            ("GetChildren", Some(n)) => conn.reply(&h, &n.on_it.iter().map(|p| (me.clone(), ObjectPath::try_from(*p).unwrap())).collect::<Vec<_>>()),
            ("GetState", Some(n)) => {
                let mut bits = vec![0u32; 2];
                n.states.iter().for_each(|s| bits[(s / 32) as usize] |= 1 << (s % 32));
                conn.reply(&h, &bits)
            }
            ("GetRole", Some(n)) => conn.reply(&h, &n.role),
            ("Get", Some(n)) => {
                let (_, what): (String, String) = m.body().deserialize().unwrap();
                conn.reply(&h, &if what == "Name" { Value::from(n.name.map_or_else(|| path.trim_start_matches('/').replace('_', "-"), String::from)) } else { Value::from(n.caret) })
            }
            ("GetRelationSet", Some(n)) => conn.reply(&h, &n.label.iter().map(|l| (2u32, vec![(me.clone(), ObjectPath::try_from(*l).unwrap())])).collect::<Vec<_>>()),
            ("GetNSelections", Some(n)) => conn.reply(&h, &i32::from(n.selected.is_some())),
            ("GetSelection", Some(n)) => conn.reply(&h, &n.selected.unwrap()),
            ("GetText", Some(n)) => {
                let (from, to): (i32, i32) = m.body().deserialize().unwrap();
                conn.reply(&h, &n.text.chars().skip(from as usize).take((to - from) as usize).collect::<String>())
            }
            _ => continue,
        };
    });
    nodes
}

#[test]
fn the_app_in_front_and_its_field_are_what_the_app_says() {
    use commonty_voice_portal::front::{front, secret, Kind};
    let long = std::time::Duration::from_secs(2);
    let bus = bus();
    let at = Some(bus.1.as_str());
    assert!(front(at, long).is_none(), "nothing answers");
    let on = |on_it: &[&'static str], states: &[u32]| Node { on_it: on_it.to_vec(), states: states.to_vec(), ..Node::default() };
    let field = |role, states: &[u32]| Node { role, states: [states, &[FOCUSED, SHOWING]].concat(), text: "Good day", caret: 4, ..Node::default() };
    let nodes = accessibility(&bus, vec![
        ("/org/a11y/atspi/accessible/root", on(&["/hangs", "/behind", "/soffice"], &[])),
        ("/behind", on(&["/behind/window"], &[])),
        ("/behind/window", on(&["/behind/secret"], &[SHOWING])),
        ("/behind/secret", field(40, &[EDITABLE])),
        ("/soffice", on(&["/window"], &[])),
        ("/window", on(&["/hidden", "/frame"], &[ACTIVE, SHOWING])),
        // what is not shown is not looked into; what says nothing of itself is (a browser's page); a frame says it has the keyboard too
        ("/hidden", on(&["/behind/secret"], &[EDITABLE])),
        ("/frame", on(&["/silent"], &[FOCUSED, SHOWING])),
        ("/silent", on(&["/field"], &[])),
        ("/field", field(61, &[EDITABLE])),
    ]);
    let set = |path, node| drop(nodes.lock().unwrap().insert(path, node));
    let f = front(at, long).unwrap();
    assert_eq!(f.app, "soffice");
    let there = f.field(long).unwrap();
    assert_eq!((there.kind, there.before(1).as_deref(), there.before(99).as_deref()), (Kind::Text, Some("d"), Some("Good")));
    // a text that is selected goes when something is typed; LibreOffice says of a cursor that it selects nothing
    set("/field", Node { selected: Some((0, 4)), ..field(61, &[EDITABLE]) });
    assert_eq!(there.before(1), None);
    set("/field", Node { selected: Some((4, 4)), ..field(61, &[EDITABLE]) });
    assert_eq!(there.before(1).as_deref(), Some("d"));
    assert!(!secret(at)());
    for (role, states, kind) in [(40, vec![EDITABLE], Some(Kind::Password)), (60, vec![], Some(Kind::Terminal)), (43, vec![], Some(Kind::Other)), (95, vec![], Some(Kind::Other)), (61, vec![], Some(Kind::Other)), (95, vec![EDITABLE], Some(Kind::Text)), (39, vec![], None)] {
        set("/field", field(role, &states));
        let there = f.field(long);
        assert_eq!(there.as_ref().map(|f| f.kind), kind, "{role}");
        assert!(kind == Some(Kind::Text) || there.is_none_or(|f| f.before(1).is_none()), "nothing is read of it");
        assert_eq!(secret(at)(), kind == Some(Kind::Password));
    }
    // a password row that says only what it is called: on itself, on what is around it, on its label, in any language
    let text = || field(61, &[EDITABLE]);
    for (name, secret_one) in [("Password", true), ("Neues Passwort", true), ("Contraseña", true), ("密码", true), ("Enter pass:", true), ("Passenger", false), ("Compass", false)] {
        let kind = if secret_one { Kind::Password } else { Kind::Text };
        let here = || f.field(long).unwrap();
        set("/field", Node { name: Some(name), ..text() });
        assert_eq!((here().kind, here().before(1).is_none(), secret(at)()), (kind, secret_one, secret_one), "{name}");
        set("/field", Node { label: Some("/label"), ..text() });
        set("/label", Node { name: Some(name), ..Node::default() });
        assert_eq!(here().kind, kind, "{name}, its label");
        set("/field", text());
        set("/frame", Node { name: Some(name), ..on(&["/silent"], &[SHOWING]) });
        assert_eq!(here().kind, kind, "{name}, the row");
        set("/frame", on(&["/silent"], &[FOCUSED, SHOWING]));
    }
    // the same place, asked again; another field, another window
    let place = f.field(long).unwrap().place();
    assert!(f.still(&place) && f.field(long).unwrap().place() == place);
    set("/field", Node { states: vec![EDITABLE, SHOWING], ..text() });
    assert!(!f.still(&place));
    set("/field", text());
    set("/window", on(&["/hidden", "/frame"], &[SHOWING]));
    assert!(!f.still(&place));
    set("/window", on(&["/hidden", "/frame"], &[ACTIVE, SHOWING]));
    // two that say they are in front; none; an X program's frame, which another draws
    set("/behind/window", on(&[], &[ACTIVE]));
    assert!(front(at, long).is_none());
    set("/behind/window", on(&[], &[]));
    set("/window", on(&[], &[]));
    assert!(front(at, long).is_none());
    set("/org/a11y/atspi/accessible/root", on(&["/mutter_x11_frames"], &[]));
    set("/mutter_x11_frames", on(&["/behind/window"], &[]));
    set("/behind/window", on(&[], &[ACTIVE]));
    assert!(front(at, long).is_none());
}
