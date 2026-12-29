//! The service's one door: a local socket that takes this user alone, by the
//! kernel's word (`commonty_agent::ipc`). One request to a connection. There is
//! none that gives the network key, takes one, or names a record
use crate::{carry, Forward, Joins};
use commonty_agent::frame::{self, Frame};
use commonty_agent::ipc::{self, Closer, Halves, Listener, Stream};
use commonty_network::Router;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// connections at once, at most
const MOST: usize = 64;
const MOST_ASKED: usize = 4096;
const TO_ASK: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Ask {
    /// the networks and forwards, as the window shows them, and which key
    State,
    /// a forward, on the port on 127.0.0.1 it had if it had one
    Forward { name: String, port: u16, local: Option<u16> },
    Unforward { local: u16 },
    /// through the system, or in the app only
    System { on: bool },
    /// internet through home, through this box of the person's, or no longer.
    /// The interface was made first
    #[cfg(target_os = "linux")]
    #[serde(rename_all = "camelCase")]
    WayOut { through: Option<String> },
    /// this connection, carried to a name and port until its end is closed
    Connect { name: String, port: u16 },
    /// the service ends; with `forget`, its key is deleted before the answer
    End { forget: bool },
}

/// `$XDG_RUNTIME_DIR/commonty-network/service.sock`: a folder of its own,
/// that the service may reach without the app's other sockets
#[cfg(target_os = "linux")]
pub fn address() -> io::Result<PathBuf> {
    let run = ipc::default_address()?;
    let run = run.parent().and_then(Path::parent).ok_or(io::ErrorKind::NotFound)?;
    Ok(run.join("commonty-network").join("service.sock"))
}

/// The same on Android, where only the app's own folder is this user's alone
#[cfg(target_os = "android")]
pub fn address(app: &Path) -> PathBuf {
    app.join("private.door").join("service.sock")
}

#[cfg(target_os = "linux")]
type WhereIs = Box<dyn Fn(&str) -> Option<commonty_transport::NodeAddr> + Send + Sync>;

pub(crate) struct Inside {
    pub joins: Arc<Joins>,
    pub router: Arc<Router>,
    pub rt: tokio::runtime::Handle,
    #[cfg(target_os = "linux")]
    pub way_out: Arc<crate::way_out::WayOut>,
    /// where a box of the person's is, by its key
    #[cfg(target_os = "linux")]
    pub where_is: WhereIs,
    /// ends the service; true: its key deleted first
    pub end: Box<dyn Fn(bool) -> Result<(), String> + Send + Sync>,
}

/// Answers on threads of its own, for as long as the process is there
pub(crate) fn open(l: Listener, inside: Inside) {
    let (inside, count) = (Arc::new(inside), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || loop {
        match l.accept() {
            Ok((s, _)) => {
                if count.fetch_add(1, Ordering::SeqCst) >= MOST {
                    count.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (inside, count) = (inside.clone(), count.clone());
                std::thread::spawn(move || {
                    if let Err(e) = answer(&s, &inside) {
                        eprintln!("network-service: a request: {e}");
                    }
                    s.closer().close();
                    count.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(e) => {
                eprintln!("network-service: {e}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
}

fn answer(s: &Stream, inside: &Inside) -> io::Result<()> {
    s.set_read_timeout(Some(TO_ASK))?;
    let (mut from, mut into) = s.halves()?;
    let Frame::Json(b) = frame::read(&mut from, MOST_ASKED)? else { return Err(io::ErrorKind::InvalidData.into()) };
    let r = match serde_json::from_slice::<Ask>(&b) {
        Err(_) => Err("no such request".to_string()),
        Ok(Ask::State) => {
            #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
            let mut v = json!({ "key": inside.router.key().hex(), "release": crate::drive::carrying::release(), "status": inside.joins.status(Some(&inside.router)) });
            #[cfg(target_os = "linux")]
            if let Some((by, is)) = inside.way_out.is() {
                v["wayOut"] = json!({ "box": by.hex(), "is": is });
            }
            Ok(v)
        }
        #[cfg(target_os = "linux")]
        Ok(Ask::WayOut { through: None }) => inside.way_out.end().map(|()| json!({})),
        #[cfg(target_os = "linux")]
        Ok(Ask::WayOut { through: Some(k) }) => match (inside.where_is)(&k) {
            Some(at) => inside.way_out.through(at).map(|()| json!({})),
            None => Err("not a box of yours".into()),
        },
        Ok(Ask::Forward { name, port, local }) => inside.joins.forward_at(&name, port, local).map(|f| json!(f)),
        Ok(Ask::Unforward { local }) => inside.joins.unforward(local).map(|()| json!({})),
        Ok(Ask::System { on }) => inside.joins.set_system(on).map(|()| json!({})),
        Ok(Ask::End { forget }) => (inside.end)(forget).map(|()| json!({})),
        Ok(Ask::Connect { name, port }) => match inside.joins.reach(&name) {
            Some((stack, ip)) => {
                s.set_read_timeout(None)?;
                frame::write_json(&mut into, &Reply::Ok(json!({})))?;
                carry(&inside.rt, &stack, (ip, port).into(), from, into);
                return Ok(());
            }
            None => Err(format!("{name} is not on a network joined here")),
        },
    };
    frame::write_json(&mut into, &r.map_or_else(Reply::No, Reply::Ok))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Reply {
    Ok(Value),
    No(String),
}

fn asked(at: &Path, a: &Ask) -> io::Result<(Result<Value, String>, Stream, Halves)> {
    let s = ipc::connect(at)?;
    s.set_read_timeout(Some(TO_ASK))?;
    let (mut from, mut into) = s.halves()?;
    frame::write_json(&mut into, a)?;
    let Frame::Json(b) = frame::read(&mut from, 4 << 20)? else { return Err(io::ErrorKind::InvalidData.into()) };
    let r = match serde_json::from_slice(&b)? {
        Reply::Ok(v) => Ok(v),
        Reply::No(why) => Err(why),
    };
    s.set_read_timeout(None)?;
    Ok((r, s, (from, into)))
}

/// The app's side: one request. An error of the first kind when no service of
/// this user answers at `at`
pub fn ask(at: &Path, a: &Ask) -> io::Result<Result<Value, String>> {
    asked(at, a).map(|(r, ..)| r)
}

/// A connection to a name and port on a network: ended when both halves are
/// dropped, or by whoever holds the closer
pub fn connect(at: &Path, name: &str, port: u16) -> io::Result<Result<(Halves, Closer), String>> {
    let (r, s, halves) = asked(at, &Ask::Connect { name: name.into(), port })?;
    Ok(r.map(|_| (halves, s.closer())))
}

/// A forward the service was asked for
pub fn forward(at: &Path, name: &str, port: u16, local: Option<u16>) -> io::Result<Result<Forward, String>> {
    let r = ask(at, &Ask::Forward { name: name.into(), port, local })?;
    Ok(r.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())))
}
