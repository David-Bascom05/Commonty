//! The portals against a stand-in desktop: a private D-Bus daemon, and a
//! thread that answers as xdg-desktop-portal does (Requests with a Response
//! signal each, the session handle as a string). The real desktops are tried
//! on the laptop; this holds the protocol as the portal documents it.
use commonty_voice_portal::{bind, keyboard, Edge, Error};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

type BindBody<'a> = (ObjectPath<'a>, Vec<(String, HashMap<String, OwnedValue>)>, String, HashMap<String, OwnedValue>);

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
    sessions: Vec<String>,
    decline_next_start: bool,
}

struct Fake {
    conn: Connection,
    log: Arc<Mutex<Log>>,
}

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
                    respond(&token_of(&opts), 0, HashMap::new());
                }
                "SelectDevices" => {
                    let (_s, opts): (ObjectPath, HashMap<String, OwnedValue>) = msg.body().deserialize().unwrap();
                    assert_eq!(u32::try_from(&**opts.get("types").unwrap()).unwrap(), 1, "keyboard only");
                    respond(&token_of(&opts), 0, HashMap::new());
                }
                "Start" => {
                    let (_s, _p, opts): (ObjectPath, String, HashMap<String, OwnedValue>) = msg.body().deserialize().unwrap();
                    let no = std::mem::take(&mut l.lock().unwrap().decline_next_start);
                    respond(&token_of(&opts), if no { 1 } else { 0 }, HashMap::new());
                }
                "NotifyKeyboardKeysym" if iface == "org.freedesktop.portal.RemoteDesktop" => {
                    let (_s, _o, keysym, state): (ObjectPath, HashMap<String, OwnedValue>, i32, u32) = msg.body().deserialize().unwrap();
                    l.lock().unwrap().keys.push((keysym, state));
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
    let (mut sc, closer) = bind(Some(&b.1), "dictate", "Dictate: hold to talk", "CTRL+ALT+space").expect("bound");
    assert_eq!(f.log.lock().unwrap().bound, [("dictate".into(), "Dictate: hold to talk".into(), "CTRL+ALT+space".into())]);
    let session = f.log.lock().unwrap().sessions[0].clone();
    // another shortcut of this session, and a session that is not ours: neither is heard
    signal(&f, "Activated", &session, "other");
    signal(&f, "Activated", "/org/freedesktop/portal/desktop/session/x/y", "dictate");
    signal(&f, "Activated", &session, "dictate");
    assert_eq!(sc.wait(), Some(Edge::Down));
    signal(&f, "Deactivated", &session, "dictate");
    assert_eq!(sc.wait(), Some(Edge::Up));
    // dropping the closer ends the wait
    drop(closer);
    assert_eq!(sc.wait(), None);
}

#[test]
fn keys_are_typed_by_keysym_press_then_release_and_a_no_is_a_no() {
    let b = bus();
    let f = fake(&b.1);
    let (kb, _closer) = keyboard(Some(&b.1)).expect("a keyboard session");
    kb.text("Hi\n你").unwrap();
    let keys = f.log.lock().unwrap().keys.clone();
    assert_eq!(keys, [(72, 1), (72, 0), (105, 1), (105, 0), (0xff0d, 1), (0xff0d, 0), (0x0100_0000 + 0x4F60, 1), (0x0100_0000 + 0x4F60, 0)]);
    // the person said no to the keyboard
    f.log.lock().unwrap().decline_next_start = true;
    assert_eq!(keyboard(Some(&b.1)).err(), Some(Error::Declined));
}

#[test]
fn no_portal_on_the_bus_is_told_so() {
    let b = bus();
    // nothing owns the portal's name here
    assert!(matches!(bind(Some(&b.1), "dictate", "d", "CTRL+x").err(), Some(Error::NoPortal | Error::Failed(_))));
}
