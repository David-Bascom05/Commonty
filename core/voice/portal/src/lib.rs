//! The desktop portals Wayland sessions have in place of a key grab and of
//! typing into other windows (docs/design/dictation.md): the GlobalShortcuts
//! portal gives the hotkey's press and release (the desktop shows its own
//! dialog to confirm the shortcut, once), and the RemoteDesktop portal types
//! keys. Both are asked over D-Bus by `zbus`; nothing here reads the keyboard
//! apart from the one shortcut the desktop reports. A connection is ended by
//! its `Closer`, so a thread waiting on it ends when the sitting does.
pub mod clipboard;
pub mod front;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::MatchRule;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SESSION: &str = "org.freedesktop.portal.Session";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// no session bus, or no portal on it
    NoPortal,
    /// the person (or the desktop) said no
    Declined,
    /// the shortcut was asked for and the desktop did not give it (the person took it out of the list)
    NotBound,
    /// the desktop asks for an app it knows by a desktop file, and has none of this name
    Unknown,
    /// it did not answer in `LONGEST`
    Silent,
    /// the caller no longer wanted it
    Ended,
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoPortal => write!(f, "this desktop has no portal for that"),
            Error::Declined => write!(f, "it was declined"),
            Error::NotBound => write!(f, "the desktop did not give the shortcut"),
            Error::Unknown => write!(f, "the desktop does not know this program"),
            Error::Silent => write!(f, "it did not answer"),
            Error::Ended => write!(f, "it was ended"),
            Error::Failed(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

/// The longest that typing waits for an answer of the desktop's: one that hangs would otherwise hold it for good.
pub const LONGEST: Duration = Duration::from_secs(3);

/// Does `ask`, which waits for the desktop, on a thread of its own, and waits for that no longer than `LONGEST` and while `still`.
/// What it gives after that is dropped there.
fn within<T: Send + 'static>(still: &dyn Fn() -> bool, ask: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, Error> {
    let (tx, rx) = channel();
    std::thread::Builder::new().spawn(move || drop(tx.send(ask()))).map_err(failed)?;
    let begun = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(answer) => return answer,
            Err(RecvTimeoutError::Disconnected) => return Err(failed("the question ended")),
            Err(RecvTimeoutError::Timeout) if !still() => return Err(Error::Ended),
            Err(RecvTimeoutError::Timeout) if begun.elapsed() >= LONGEST => return Err(Error::Silent),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Why a call that waits no longer than `LONGEST` gave nothing.
fn unanswered(e: zbus::Error) -> Error {
    match &e {
        zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => Error::Silent,
        _ => failed(e),
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Edge {
    Down,
    Up,
}

/// Ends the connection when dropped, so what waits on it ends too.
pub struct Closer(Option<Connection>);

impl Drop for Closer {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            let _ = c.close();
        }
    }
}

pub struct Shortcut {
    /// What the desktop says each shortcut is now ("Ctrl+Alt+Space"), as the person chose it in its dialog; "" where it does not say.
    /// None: it did not give that one. The first is always given
    pub given: Vec<Option<String>>,
    conn: Connection,
    portal: String,
    session: String,
    ids: Vec<String>,
    signals: MessageIterator,
}

/// A name no other program can guess (the portal answers at a path made of it).
fn token(what: &str) -> Result<String, Error> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(failed)?;
    Ok(format!("commonty_{what}_{:032x}", u128::from_ne_bytes(b)))
}

/// The portal's own address on the bus, which the bus gives and no other program can have: the portal is started if it does not
/// run. Its well-known name does not do: a signal says only the address it came from.
fn owner(conn: &Connection) -> Result<String, Error> {
    let bus = |method: &str| conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), method, &DESTINATION);
    let _ = conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "StartServiceByName", &(DESTINATION, 0u32));
    let answer = bus("GetNameOwner").map_err(|_| Error::NoPortal)?;
    answer.body().deserialize::<String>().map_err(failed)
}

/// Whether the bus says that this message is from `portal`.
fn from(msg: &zbus::Message, portal: &str) -> bool {
    msg.header().sender().is_some_and(|s| s.as_str() == portal)
}

/// The Request object's path the portal will answer on, as the portal builds it.
fn request_path(conn: &Connection, token: &str) -> Result<String, Error> {
    let name = conn.unique_name().ok_or(Error::NoPortal)?.as_str().trim_start_matches(':').replace('.', "_");
    Ok(format!("/org/freedesktop/portal/desktop/request/{name}/{token}"))
}

/// Calls a portal method that answers with a Request, and waits for its Response:
/// the signal is subscribed to before the call, so it cannot be missed.
fn ask(conn: &Connection, portal: &str, interface: &str, method: &str, handle: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<HashMap<String, OwnedValue>, Error> {
    let path = request_path(conn, handle)?;
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(portal).map_err(failed)?.interface(REQUEST).map_err(failed)?.member("Response").map_err(failed)?.path(path.as_str()).map_err(failed)?.build();
    let mut responses = MessageIterator::for_match_rule(rule, conn, Some(8)).map_err(failed)?;
    conn.call_method(Some(portal), PATH, Some(interface), method, body).map_err(|e| match e {
        // "An app id is required"
        zbus::Error::MethodError(name, ..) if name.as_str() == "org.freedesktop.portal.Error.NotAllowed" => Error::Unknown,
        zbus::Error::MethodError(..) | zbus::Error::NameTaken => Error::NoPortal,
        other => failed(other),
    })?;
    let msg = loop {
        let msg = responses.next().ok_or(Error::NoPortal)?.map_err(failed)?;
        // another program may send to this one alone, whatever was subscribed to
        if from(&msg, portal) {
            break msg;
        }
    };
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().map_err(failed)?;
    match code {
        0 => Ok(results),
        1 => Err(Error::Declined),
        _ => Err(Error::Failed("the portal could not do it".into())),
    }
}

fn session_of(results: &HashMap<String, OwnedValue>) -> Result<String, Error> {
    let v = results.get("session_handle").ok_or_else(|| Error::Failed("no session".into()))?;
    // the portal sends the handle as a string (older ones as a path)
    if let Ok(s) = <&str>::try_from(&**v) {
        return Ok(s.to_string());
    }
    ObjectPath::try_from(&**v).map(|p| p.to_string()).map_err(|_| Error::Failed("no session".into()))
}

/// A connection the portal knows as this app's, for a program that was not started from its desktop file (or runs outside a
/// sandbox). It knows it by the connection alone: what asks must have said it itself, or the portal has no name for its question and
/// refuses a shortcut ("An app id is required", 1.21). It takes only the name of an installed desktop file (app/tauri/known.desktop).
/// Older portals have no such call: that is fine.
fn app_bus(address: Option<&str>, app_id: &str) -> Result<Connection, Error> {
    let conn = session_bus(address)?;
    let _ = conn.call_method(Some(DESTINATION), PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &(app_id, HashMap::<&str, Value>::new()));
    Ok(conn)
}

/// Binds shortcuts, in one question, and listens for them. Each: its id, what the person is shown, and the trigger the app would
/// like, such as "CTRL+ALT+space". The first is the one that is needed.
pub fn bind(address: Option<&str>, app_id: &str, wanted: &[(&str, &str, &str)]) -> Result<(Shortcut, Closer), Error> {
    let conn = app_bus(address, app_id)?;
    let closer = Closer(Some(conn.clone()));
    let portal = owner(&conn)?;
    let handle = token("bind")?;
    let session_token = token("session")?;
    let first = token("create")?;
    let results = ask(
        &conn,
        &portal,
        SHORTCUTS,
        "CreateSession",
        &first,
        &(HashMap::from([("handle_token", Value::from(first.as_str())), ("session_handle_token", Value::from(session_token.as_str()))]),),
    )?;
    let session = session_of(&results)?;
    let shortcuts: Vec<(&str, HashMap<&str, Value>)> = wanted.iter().map(|(id, description, trigger)| (*id, HashMap::from([("description", Value::from(*description)), ("preferred_trigger", Value::from(*trigger))]))).collect();
    let bound = ask(
        &conn,
        &portal,
        SHORTCUTS,
        "BindShortcuts",
        &handle,
        &(ObjectPath::try_from(session.as_str()).map_err(failed)?, shortcuts, "", HashMap::from([("handle_token", Value::from(handle.as_str()))])),
    )?;
    // the desktop answers with the shortcuts it bound and what each is now: the person may have changed the
    // trigger or taken the shortcut out in its dialog. A desktop that sends no list is taken to have bound it.
    let given = match bound.get("shortcuts") {
        None => vec![Some(String::new()); wanted.len()],
        Some(list) => {
            let list: Vec<(String, HashMap<String, OwnedValue>)> = list.try_clone().ok().and_then(|v| v.try_into().ok()).unwrap_or_default();
            let now = |(id, ..): &(&str, &str, &str)| list.iter().find(|(name, _)| name == id).map(|s| s.1.get("trigger_description").and_then(|v| <&str>::try_from(&**v).ok()).unwrap_or_default().to_string());
            wanted.iter().map(now).collect()
        }
    };
    if given.first().is_none_or(Option::is_none) {
        return Err(Error::NotBound);
    }
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(portal.as_str()).map_err(failed)?.interface(SHORTCUTS).map_err(failed)?.build();
    let signals = MessageIterator::for_match_rule(rule, &conn, Some(16)).map_err(failed)?;
    Ok((Shortcut { given, conn, portal, session, ids: wanted.iter().map(|w| w.0.to_string()).collect(), signals }, closer))
}

impl Shortcut {
    /// The next press or release, and which shortcut's, by its place in what was wanted; None once the connection is closed.
    pub fn wait(&mut self) -> Option<(usize, Edge)> {
        loop {
            let msg = self.signals.next()?.ok()?;
            if !from(&msg, &self.portal) {
                continue;
            }
            let header = msg.header();
            let member = header.member().map(|m| m.as_str().to_string()).unwrap_or_default();
            let edge = match member.as_str() {
                "Activated" => Edge::Down,
                "Deactivated" => Edge::Up,
                _ => continue,
            };
            let body = msg.body();
            let Ok((session, id, _time, _opts)) = body.deserialize::<(ObjectPath, String, u64, HashMap<String, OwnedValue>)>() else { continue };
            // only this session's, and only its own shortcuts
            if session.as_str() != self.session {
                continue;
            }
            if let Some(which) = self.ids.iter().position(|i| *i == id) {
                return Some((which, edge));
            }
        }
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

/// Typing through the RemoteDesktop portal: a keyboard-only session the person
/// allowed once.
#[derive(Clone)]
pub struct Keyboard {
    conn: Connection,
    portal: String,
    session: String,
    /// the desktop ended the session (the person may, by its sharing sign)
    ended: Arc<AtomicBool>,
}

/// Opens the keyboard session. The desktop asks the person; with the token it gave last time (`restore`) it
/// may not ask again, and it gives a token for the next time (the third part of the answer).
pub fn keyboard(address: Option<&str>, app_id: &str, restore: Option<&str>) -> Result<(Keyboard, Closer, Option<String>), Error> {
    let conn = app_bus(address, app_id)?;
    let closer = Closer(Some(conn.clone()));
    let portal = owner(&conn)?;
    let first = token("rd")?;
    let session_token = token("rdsession")?;
    let results = ask(&conn, &portal, REMOTE, "CreateSession", &first, &(HashMap::from([("handle_token", Value::from(first.as_str())), ("session_handle_token", Value::from(session_token.as_str()))]),))?;
    let session = session_of(&results)?;
    let ended = Arc::new(AtomicBool::new(false));
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(portal.as_str()).map_err(failed)?.interface(SESSION).map_err(failed)?.member("Closed").map_err(failed)?.path(session.as_str()).map_err(failed)?.build();
    let closes = MessageIterator::for_match_rule(rule, &conn, Some(1)).map_err(failed)?;
    let (from_portal, over) = (portal.clone(), ended.clone());
    // it ends with the session or with the connection, which the closer ends
    std::thread::spawn(move || if closes.flatten().any(|m| from(&m, &from_portal)) {
        over.store(true, Ordering::Relaxed);
    });
    let sel = token("rdsel")?;
    // 1: keyboard
    let mut options = HashMap::from([("handle_token", Value::from(sel.as_str())), ("types", Value::from(1u32)), ("persist_mode", Value::from(2u32))]);
    if let Some(t) = restore.filter(|t| !t.is_empty()) {
        options.insert("restore_token", Value::from(t));
    }
    ask(&conn, &portal, REMOTE, "SelectDevices", &sel, &(ObjectPath::try_from(session.as_str()).map_err(failed)?, options))?;
    let start = token("rdstart")?;
    let started = ask(&conn, &portal, REMOTE, "Start", &start, &(ObjectPath::try_from(session.as_str()).map_err(failed)?, "", HashMap::from([("handle_token", Value::from(start.as_str()))])))?;
    // the person may have allowed the session but not the keyboard
    if let Some(devices) = started.get("devices").and_then(|v| u32::try_from(&**v).ok()) {
        if devices & 1 == 0 {
            return Err(Error::Declined);
        }
    }
    let next = started.get("restore_token").and_then(|v| <&str>::try_from(&**v).ok()).map(str::to_string);
    Ok((Keyboard { conn, portal, session, ended }, closer, next))
}

/// The version of KDE's window manager that runs on this bus: (6, 6). None: none does.
pub fn kwin(address: Option<&str>) -> Option<(u32, u32)> {
    let said = session_bus(address).ok()?.call_method(Some("org.kde.KWin"), "/KWin", Some("org.kde.KWin"), "supportInformation", &()).ok()?;
    let said: String = said.body().deserialize().ok()?;
    let mut version = said.lines().find_map(|l| l.strip_prefix("KWin version: "))?.trim().split('.').map(|n| n.parse().ok());
    Some((version.next()??, version.next()??))
}

/// KDE's keyboard on the first of its layouts, until this is dropped. KWin (6.6) looks a character up in the layout in use, and then
/// presses its key as in the first; and for one the layout lacks it goes to the first by itself.
pub struct FirstLayout {
    /// its calls wait no longer than `LONGEST`
    conn: Connection,
    was: u32,
    /// a key was sent, and it is not known yet that it is through
    behind: Arc<AtomicBool>,
}

const LAYOUTS: &str = "org.kde.keyboard";
const REMOTE_OF_KDE: &str = "org.freedesktop.impl.portal.RemoteDesktop";

fn layouts(conn: &Connection, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<zbus::Message, Error> {
    conn.call_method(Some(LAYOUTS), "/Layouts", Some("org.kde.KeyboardLayouts"), method, body).map_err(unanswered)
}

/// Goes to the first layout. Err: it could not be told or changed, and a text would come out wrong; or it took too long, or `still`
/// ended it, and then the layout is as it was.
pub fn first_layout(address: Option<&str>, still: &dyn Fn() -> bool) -> Result<FirstLayout, Error> {
    let address = address.map(str::to_string);
    within(still, move || {
        let bus = match &address {
            Some(a) => Builder::address(a.as_str()).map_err(failed)?,
            None => Builder::session().map_err(|_| Error::NoPortal)?,
        };
        let conn = bus.method_timeout(LONGEST).build().map_err(failed)?;
        let was: u32 = layouts(&conn, "getLayout", &())?.body().deserialize().map_err(failed)?;
        // held from here on: also a change that was not told to have been made is taken back
        let first = FirstLayout { conn, was, behind: Arc::default() };
        if was != 0 && !layouts(&first.conn, "setLayout", &0u32)?.body().deserialize::<bool>().map_err(failed)? {
            return Err(Error::Failed("the keyboard's layout could not be changed".into()));
        }
        Ok(first)
    })
}

/// Waits until KWin has come as far as the last key; called after each. Nothing says of a key that it is through, but both that
/// it goes through, KDE's portal and then KWin, answer a question in the same loop as they pass keys on: once the second answer
/// is there, what came before the first is done. Without this KWin falls behind: for a character the layout lacks it makes two
/// keyboard maps, long after the portal has answered, and a lock or the person's own layout would come in the middle of the text.
fn through(conn: &Connection) -> Result<(), Error> {
    for _ in 0..2 {
        // not Ping, which another thread of the portal's answers. An error is an answer too
        let asked = (REMOTE_OF_KDE, "version");
        match conn.call_method(Some("org.freedesktop.impl.portal.desktop.kde"), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &asked) {
            Ok(_) | Err(zbus::Error::MethodError(..)) => {}
            Err(e) => return Err(unanswered(e)),
        }
    }
    for _ in 0..2 {
        layouts(conn, "getLayout", &())?;
    }
    Ok(())
}

impl Drop for FirstLayout {
    fn drop(&mut self) {
        if self.was == 0 {
            return;
        }
        // a map that KWin made after all puts the person on the first layout again
        for wait in [150, 100, 200] {
            std::thread::sleep(Duration::from_millis(wait));
            // a portal that hangs is not waited for once more: the person's layout is what counts now
            if !self.behind.load(Ordering::Relaxed) && through(&self.conn).is_err() {
                self.behind.store(true, Ordering::Relaxed);
            }
            match layouts(&self.conn, "getLayout", &()) {
                Ok(m) if m.body().deserialize::<u32>().is_ok_and(|now| now == self.was) => {}
                Ok(_) => drop(layouts(&self.conn, "setLayout", &self.was)),
                // KWin itself hangs: it finds this when it goes on
                Err(_) => {
                    let _ = layouts(&self.conn, "setLayout", &self.was);
                    return;
                }
            }
        }
    }
}

/// Left and right Ctrl, Shift, Alt and Super, as the keyboard numbers them
const HELD: [i32; 8] = [29, 97, 42, 54, 56, 100, 125, 126];
pub const CONTROL: i32 = 29;
pub const SHIFT: i32 = 42;
pub const LEFT: i32 = 105;
pub const RIGHT: i32 = 106;

/// Which of KDE's layouts is in use, from 0.
pub fn layout_in_use(address: Option<&str>) -> Option<u32> {
    layouts(&session_bus(address).ok()?, "getLayout", &()).ok()?.body().deserialize().ok()
}

/// A character's keysym: itself up to 0xff, and 0x01000000 + the code point above.
pub fn keysym(c: char) -> i32 {
    if (c as u32) < 0x100 { c as i32 } else { 0x0100_0000 + c as i32 }
}

impl Keyboard {
    /// `key`, and with KDE's first layout waits until KWin has come as far as it, both `within`.
    pub fn press(&self, keysym: i32, first: Option<&FirstLayout>, still: &dyn Fn() -> bool) -> Result<(), Error> {
        let (kb, first) = (self.clone(), first.map(|f| (f.conn.clone(), f.behind.clone())));
        within(still, move || {
            let Some((conn, behind)) = first else { return kb.key(keysym) };
            behind.store(true, Ordering::Relaxed);
            kb.key(keysym)?;
            through(&conn)?;
            behind.store(false, Ordering::Relaxed);
            Ok(())
        })
    }

    /// Presses and releases one key by its keysym (X's keysym numbers: ASCII is the character).
    pub fn key(&self, keysym: i32) -> Result<(), Error> {
        self.hold(keysym, true)?;
        self.hold(keysym, false)
    }

    /// Presses a key down, or lets it go.
    pub fn hold(&self, keysym: i32, down: bool) -> Result<(), Error> {
        self.notify("NotifyKeyboardKeysym", keysym, down)
    }

    /// The same by the key's own number (evdev's). In KDE only this is a key held for the ones that follow: for each keysym KWin sets the
    /// held ones aside, so that Ctrl and v by keysym are the letter v.
    pub fn hold_code(&self, code: i32, down: bool) -> Result<(), Error> {
        self.notify("NotifyKeyboardKeycode", code, down)
    }

    /// Presses `keys` one after the other with `with` held, by their numbers, whatever the person still holds of the shortcut: KWin has
    /// one state for every keyboard, so Ctrl, Alt, Shift and Super are let go in it first. `still` is asked before each key.
    pub fn with_held(&self, with: i32, keys: &[i32], still: &dyn Fn() -> bool) -> Result<(), Error> {
        for held in HELD {
            self.hold_code(held, false)?;
        }
        if !still() {
            return Err(Error::Ended);
        }
        self.hold_code(with, true)?;
        let done = keys.iter().try_for_each(|k| {
            if !still() {
                return Err(Error::Ended);
            }
            self.hold_code(*k, true)?;
            self.hold_code(*k, false)
        });
        self.hold_code(with, false).and(done)
    }

    fn notify(&self, method: &str, key: i32, down: bool) -> Result<(), Error> {
        let session = ObjectPath::try_from(self.session.as_str()).map_err(failed)?;
        if self.ended.load(Ordering::Relaxed) {
            return Err(Error::Failed("it closed Dictation's keyboard".into()));
        }
        self.conn.call_method(Some(self.portal.as_str()), PATH, Some(REMOTE), method, &(&session, HashMap::<&str, Value>::new(), key, u32::from(down))).map_err(failed).map(drop)
    }
}

/// The name the running app takes while a shortcut the desktop itself holds may start and stop a dictation, and the one call it
/// answers there (`presses`, `press`).
pub const DICTATION: &str = "org.commonty.app.Dictation";
pub const DICTATION_PATH: &str = "/org/commonty/app/Dictation";

fn session_bus(address: Option<&str>) -> Result<Connection, Error> {
    match address {
        Some(a) => Builder::address(a).map_err(failed)?.build().map_err(failed),
        None => Connection::session().map_err(|_| Error::NoPortal),
    }
}

/// The presses of a shortcut that the desktop holds, answered while this is waited on.
pub struct Presses {
    conn: Connection,
    calls: MessageIterator,
}

/// Which shortcut of the person's own it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Dictate,
    /// the one for the selected text
    Command,
}

impl Pressed {
    /// What is called for it.
    pub fn method(self) -> &'static str {
        match self {
            Pressed::Dictate => "Press",
            Pressed::Command => "Command",
        }
    }
}

/// Takes the name for as long as the closer is kept.
pub fn presses(address: Option<&str>) -> Result<(Presses, Closer), Error> {
    let conn = session_bus(address)?;
    let calls = MessageIterator::from(conn.clone());
    conn.request_name_with_flags(DICTATION, zbus::fdo::RequestNameFlags::DoNotQueue.into()).map_err(failed)?;
    Ok((Presses { conn: conn.clone(), calls }, Closer(Some(conn))))
}

impl Presses {
    /// Waits for the next press. None once the closer is dropped. A caller learns only that it was heard.
    pub fn wait(&mut self) -> Option<Pressed> {
        while let Some(Ok(msg)) = self.calls.next() {
            let h = msg.header();
            if h.message_type() != zbus::message::Type::MethodCall {
                continue;
            }
            let which = [Pressed::Dictate, Pressed::Command].into_iter().find(|p| h.member().is_some_and(|m| m.as_str() == p.method()));
            if let Some(which) = which.filter(|_| h.path().is_some_and(|p| p.as_str() == DICTATION_PATH)) {
                let _ = self.conn.reply(&h, &());
                return Some(which);
            }
            let _ = self.conn.reply_error(&h, "org.freedesktop.DBus.Error.UnknownMethod", &"only Press and Command");
        }
        None
    }
}

/// Tells the running app that the shortcut was pressed. False: no app listens (it is closed, locked, or Dictation is off).
pub fn press(address: Option<&str>) -> Result<bool, Error> {
    let conn = session_bus(address)?;
    match conn.call_method(Some(DICTATION), DICTATION_PATH, Some(DICTATION), "Press", &()) {
        Ok(_) => Ok(true),
        Err(zbus::Error::MethodError(name, ..)) if name.as_str().ends_with(".ServiceUnknown") || name.as_str().ends_with(".NameHasNoOwner") => Ok(false),
        Err(e) => Err(failed(e)),
    }
}

/// The desktop's own notice as a sign on the screen: one, whose words change. It never takes the keyboard.
pub struct Sign {
    conn: Connection,
    icon: String,
    shown: u32,
}

const NOTICES: &str = "org.freedesktop.Notifications";
const NOTICES_PATH: &str = "/org/freedesktop/Notifications";

impl Sign {
    pub fn new(address: Option<&str>, icon: &str) -> Result<Sign, Error> {
        Ok(Sign { conn: session_bus(address)?, icon: icon.to_string(), shown: 0 })
    }

    /// Shows these words in the place of the last ones. `stays`: until they change or are taken down; else the desktop takes them
    /// down after a few seconds. Never kept in the desktop's list.
    pub fn show(&mut self, title: &str, body: &str, stays: bool) {
        // urgent is what a desktop leaves standing, and shows over a film too
        let hints = HashMap::from([("transient", Value::from(true)), ("urgency", Value::from(if stays { 2u8 } else { 1u8 })), ("desktop-entry", Value::from(self.icon.as_str()))]);
        let expire: i32 = if stays { 0 } else { 6000 };
        let said = self.conn.call_method(Some(NOTICES), NOTICES_PATH, Some(NOTICES), "Notify", &("Commonty", self.shown, self.icon.as_str(), title, body, Vec::<&str>::new(), hints, expire));
        self.shown = said.ok().and_then(|m| m.body().deserialize().ok()).unwrap_or(0);
    }

    pub fn hide(&mut self) {
        let id = std::mem::take(&mut self.shown);
        if id != 0 {
            let _ = self.conn.call_method(Some(NOTICES), NOTICES_PATH, Some(NOTICES), "CloseNotification", &(id,));
        }
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        self.hide();
    }
}
