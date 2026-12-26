//! The desktop portals Wayland sessions have in place of a key grab and of
//! typing into other windows (docs/design/dictation.md): the GlobalShortcuts
//! portal gives the hotkey's press and release (the desktop shows its own
//! dialog to confirm the shortcut, once), and the RemoteDesktop portal types
//! keys. Both are asked over D-Bus by `zbus`; nothing here reads the keyboard
//! apart from the one shortcut the desktop reports. A connection is ended by
//! its `Closer`, so a thread waiting on it ends when the sitting does.
use std::collections::HashMap;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::MatchRule;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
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
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoPortal => write!(f, "this desktop has no portal for that"),
            Error::Declined => write!(f, "it was declined"),
            Error::NotBound => write!(f, "the desktop did not give the shortcut"),
            Error::Failed(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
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
    /// what the desktop says the shortcut is now ("Ctrl+Alt+Space"), as the person chose it in its dialog
    pub trigger: Option<String>,
    conn: Connection,
    session: String,
    id: String,
    signals: MessageIterator,
}

fn token(what: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("commonty_{what}_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// The Request object's path the portal will answer on, as the portal builds it.
fn request_path(conn: &Connection, token: &str) -> Result<String, Error> {
    let name = conn.unique_name().ok_or(Error::NoPortal)?.as_str().trim_start_matches(':').replace('.', "_");
    Ok(format!("/org/freedesktop/portal/desktop/request/{name}/{token}"))
}

/// Calls a portal method that answers with a Request, and waits for its Response:
/// the signal is subscribed to before the call, so it cannot be missed.
fn ask(conn: &Connection, interface: &str, method: &str, handle: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<HashMap<String, OwnedValue>, Error> {
    let path = request_path(conn, handle)?;
    let rule = MatchRule::builder().msg_type(Type::Signal).interface(REQUEST).map_err(failed)?.member("Response").map_err(failed)?.path(path.as_str()).map_err(failed)?.build();
    let mut responses = MessageIterator::for_match_rule(rule, conn, Some(8)).map_err(failed)?;
    conn.call_method(Some(DESTINATION), PATH, Some(interface), method, body).map_err(|e| match e {
        zbus::Error::MethodError(..) | zbus::Error::NameTaken => Error::NoPortal,
        other => failed(other),
    })?;
    let msg = responses.next().ok_or(Error::NoPortal)?.map_err(failed)?;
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

/// Tells the portal which app this is, for a program that was not started from its desktop file (or runs
/// outside a sandbox): without it a desktop may show the shortcut dialog with no name, or refuse. Older
/// portals have no such call and a registered app cannot register again: both answers are fine.
pub fn register(address: Option<&str>, app_id: &str) {
    let conn = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a).and_then(|b| b.build()).ok(),
        None => Connection::session().ok(),
    };
    if let Some(conn) = conn {
        let _ = conn.call_method(Some(DESTINATION), PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &(app_id, HashMap::<&str, Value>::new()));
    }
}

/// Binds one shortcut (`id`, shown to the person as `description`, with the trigger
/// the app would like, such as "CTRL+ALT+space") and listens for it.
pub fn bind(address: Option<&str>, id: &str, description: &str, trigger: &str) -> Result<(Shortcut, Closer), Error> {
    let conn = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a).map_err(failed)?.build().map_err(failed)?,
        None => Connection::session().map_err(|_| Error::NoPortal)?,
    };
    let closer = Closer(Some(conn.clone()));
    let handle = token("bind");
    let session_token = token("session");
    let first = token("create");
    let results = ask(
        &conn,
        SHORTCUTS,
        "CreateSession",
        &first,
        &(HashMap::from([("handle_token", Value::from(first.as_str())), ("session_handle_token", Value::from(session_token.as_str()))]),),
    )?;
    let session = session_of(&results)?;
    let shortcut: (&str, HashMap<&str, Value>) = (id, HashMap::from([("description", Value::from(description)), ("preferred_trigger", Value::from(trigger))]));
    let bound = ask(
        &conn,
        SHORTCUTS,
        "BindShortcuts",
        &handle,
        &(ObjectPath::try_from(session.as_str()).map_err(failed)?, vec![shortcut], "", HashMap::from([("handle_token", Value::from(handle.as_str()))])),
    )?;
    // the desktop answers with the shortcuts it bound and what each is now: the person may have changed the
    // trigger or taken the shortcut out in its dialog. A desktop that sends no list is taken to have bound it.
    let trigger = match bound.get("shortcuts") {
        None => None,
        Some(list) => {
            let list: Vec<(String, HashMap<String, OwnedValue>)> = list.try_clone().ok().and_then(|v| v.try_into().ok()).unwrap_or_default();
            let mine = list.into_iter().find(|(name, _)| name == id).ok_or(Error::NotBound)?;
            mine.1.get("trigger_description").and_then(|v| <&str>::try_from(&**v).ok()).map(str::to_string).filter(|t| !t.is_empty())
        }
    };
    let rule = MatchRule::builder().msg_type(Type::Signal).interface(SHORTCUTS).map_err(failed)?.build();
    let signals = MessageIterator::for_match_rule(rule, &conn, Some(16)).map_err(failed)?;
    Ok((Shortcut { trigger, conn, session, id: id.to_string(), signals }, closer))
}

impl Shortcut {
    /// The next press or release of the shortcut; None once the connection is closed.
    pub fn wait(&mut self) -> Option<Edge> {
        loop {
            let msg = self.signals.next()?.ok()?;
            let header = msg.header();
            let member = header.member().map(|m| m.as_str().to_string()).unwrap_or_default();
            let edge = match member.as_str() {
                "Activated" => Edge::Down,
                "Deactivated" => Edge::Up,
                _ => continue,
            };
            let body = msg.body();
            let Ok((session, id, _time, _opts)) = body.deserialize::<(ObjectPath, String, u64, HashMap<String, OwnedValue>)>() else { continue };
            // only this session's, and only the one shortcut
            if session.as_str() == self.session && id == self.id {
                return Some(edge);
            }
        }
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

/// Typing through the RemoteDesktop portal: a keyboard-only session the person
/// allowed once.
pub struct Keyboard {
    conn: Connection,
    session: String,
}

/// Opens the keyboard session. The desktop asks the person; with the token it gave last time (`restore`) it
/// may not ask again, and it gives a token for the next time (the third part of the answer).
pub fn keyboard(address: Option<&str>, restore: Option<&str>) -> Result<(Keyboard, Closer, Option<String>), Error> {
    let conn = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a).map_err(failed)?.build().map_err(failed)?,
        None => Connection::session().map_err(|_| Error::NoPortal)?,
    };
    let closer = Closer(Some(conn.clone()));
    let first = token("rd");
    let session_token = token("rdsession");
    let results = ask(&conn, REMOTE, "CreateSession", &first, &(HashMap::from([("handle_token", Value::from(first.as_str())), ("session_handle_token", Value::from(session_token.as_str()))]),))?;
    let session = session_of(&results)?;
    let sel = token("rdsel");
    // 1: keyboard
    let mut options = HashMap::from([("handle_token", Value::from(sel.as_str())), ("types", Value::from(1u32)), ("persist_mode", Value::from(2u32))]);
    if let Some(t) = restore.filter(|t| !t.is_empty()) {
        options.insert("restore_token", Value::from(t));
    }
    ask(&conn, REMOTE, "SelectDevices", &sel, &(ObjectPath::try_from(session.as_str()).map_err(failed)?, options))?;
    let start = token("rdstart");
    let started = ask(&conn, REMOTE, "Start", &start, &(ObjectPath::try_from(session.as_str()).map_err(failed)?, "", HashMap::from([("handle_token", Value::from(start.as_str()))])))?;
    // the person may have allowed the session but not the keyboard
    if let Some(devices) = started.get("devices").and_then(|v| u32::try_from(&**v).ok()) {
        if devices & 1 == 0 {
            return Err(Error::Declined);
        }
    }
    let next = started.get("restore_token").and_then(|v| <&str>::try_from(&**v).ok()).map(str::to_string);
    Ok((Keyboard { conn, session }, closer, next))
}

impl Keyboard {
    /// Presses and releases one key by its keysym (X's keysym numbers: ASCII is the character).
    pub fn key(&self, keysym: i32) -> Result<(), Error> {
        let session = ObjectPath::try_from(self.session.as_str()).map_err(failed)?;
        for state in [1u32, 0u32] {
            self.conn.call_method(Some(DESTINATION), PATH, Some(REMOTE), "NotifyKeyboardKeysym", &(&session, HashMap::<&str, Value>::new(), keysym, state)).map_err(failed)?;
        }
        Ok(())
    }

    /// Types characters (each by its keysym; the Return key is 0xff0d).
    pub fn text(&self, text: &str) -> Result<(), Error> {
        for c in text.chars() {
            if c == '\n' {
                self.key(0xff0d)?;
            } else {
                // Unicode characters have keysyms of 0x01000000 + the code point
                let sym = if (c as u32) < 0x100 { c as i32 } else { 0x0100_0000 + c as i32 };
                self.key(sym)?;
            }
        }
        Ok(())
    }
}
