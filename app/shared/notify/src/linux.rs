//! org.freedesktop.Notifications, on the session's bus
use crate::{Pressed, Shown, System};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

// the desktop's numbers of what is shown -> our keys
type Ids = Arc<Mutex<HashMap<u32, String>>>;

struct Desktop {
    to: Proxy<'static>,
    ids: Ids,
    markup: bool,
}

pub fn open(pressed: Pressed) -> Option<Box<dyn System>> {
    match Connection::session().and_then(|c| Desktop::at(c, pressed)) {
        Ok(d) => Some(Box::new(d)),
        Err(e) => {
            eprintln!("notifications: this desktop shows none: {e}");
            None
        }
    }
}

impl Desktop {
    fn at(conn: Connection, pressed: Pressed) -> zbus::Result<Desktop> {
        let to = Proxy::new(&conn, NAME, PATH, NAME)?;
        let can: Vec<String> = to.call("GetCapabilities", &())?;
        let ids = Ids::default();
        for (signal, press) in [("ActionInvoked", true), ("NotificationClosed", false)] {
            let mut said = to.receive_signal(signal)?;
            let (ids, pressed) = (ids.clone(), pressed.clone());
            std::thread::Builder::new().name("notification signals".into()).spawn(move || {
                for m in &mut said {
                    // the second is the action's name, or why it closed
                    let body = m.body();
                    let id = if press { body.deserialize::<(u32, String)>().map(|b| b.0) } else { body.deserialize::<(u32, u32)>().map(|b| b.0) };
                    let Ok(id) = id else { continue };
                    let key = {
                        let mut ids = ids.lock().unwrap_or_else(|e| e.into_inner());
                        if press { ids.get(&id).cloned() } else { ids.remove(&id); None }
                    };
                    if let Some(key) = key {
                        pressed(&key);
                    }
                }
            })?;
        }
        Ok(Desktop { to, ids, markup: can.iter().any(|c| c == "body-markup") })
    }

    fn id_of(&self, key: &str) -> Option<u32> {
        self.ids.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(_, k)| *k == key).map(|(id, _)| *id)
    }
}

impl System for Desktop {
    fn show(&mut self, n: &Shown) {
        let text = if self.markup { plain(&n.text) } else { n.text.clone() };
        let hints = HashMap::from([("desktop-entry", Value::from("Commonty"))]);
        let was = self.id_of(&n.key).unwrap_or(0);
        let sent: zbus::Result<u32> = self.to.call("Notify", &("Commonty", was, "org.commonty.app", &n.title, text, ["default", "Open"].as_slice(), hints, -1i32));
        match sent {
            Ok(id) => {
                let mut ids = self.ids.lock().unwrap_or_else(|e| e.into_inner());
                ids.retain(|_, k| *k != n.key);
                ids.insert(id, n.key.clone());
            }
            Err(e) => eprintln!("notifications: not shown: {e}"),
        }
    }

    fn take(&mut self, keys: &[String]) {
        for key in keys {
            if let Some(id) = self.id_of(key) {
                let _: zbus::Result<()> = self.to.call("CloseNotification", &(id,));
            }
        }
    }
}

// a desktop that reads markup shows someone's "<b>" as they wrote it
fn plain(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    type Said = (u32, String, String, Vec<String>);

    // a desktop: numbers what it is handed, and says what it was handed
    struct Standin {
        given: u32,
        said: mpsc::Sender<Said>,
        closed: mpsc::Sender<u32>,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Standin {
        fn get_capabilities(&self) -> Vec<String> {
            vec!["body".into(), "body-markup".into(), "actions".into()]
        }
        #[allow(clippy::too_many_arguments)] // the interface's own
        fn notify(&mut self, _app: String, replaces: u32, _icon: String, title: String, text: String, actions: Vec<String>, _hints: HashMap<String, zbus::zvariant::OwnedValue>, _timeout: i32) -> u32 {
            self.given += u32::from(replaces == 0);
            let id = if replaces == 0 { self.given } else { replaces };
            self.said.send((id, title, text, actions)).unwrap();
            id
        }
        fn close_notification(&self, id: u32) {
            self.closed.send(id).unwrap();
        }
    }

    #[test]
    fn a_desktop_shows_replaces_presses_and_takes_away() {
        const WAIT: Duration = Duration::from_secs(20);
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let ((said, heard), (closed, gone), (press, pressed)) = (mpsc::channel(), mpsc::channel(), mpsc::channel());
        let server = std::thread::spawn(move || {
            let b = zbus::blocking::connection::Builder::async_io_unix_stream(theirs).server(zbus::Guid::generate()).unwrap().p2p();
            b.serve_at(PATH, Standin { given: 6, said, closed }).unwrap().build().unwrap()
        });
        let conn = zbus::blocking::connection::Builder::async_io_unix_stream(ours).p2p().build().unwrap();
        let server = server.join().unwrap();
        let mut d = Desktop::at(conn, Arc::new(move |k: &str| press.send(k.to_string()).unwrap())).unwrap();
        let note = |key: &str, text: &str| Shown { key: key.into(), app: "projects", name: "Projects".into(), title: "Ann <3".into(), text: text.into() };
        d.show(&note("k1", "<b>R&D</b>"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), (7, "Ann <3".into(), "&lt;b&gt;R&amp;D&lt;/b&gt;".into(), vec!["default".into(), "Open".into()]));
        d.show(&note("k2", "x"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap().0, 8);
        d.show(&note("k1", "again"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap().0, 7, "the later one takes the place of the first");
        server.emit_signal(None::<&str>, PATH, NAME, "ActionInvoked", &(8u32, "default")).unwrap();
        assert_eq!(pressed.recv_timeout(WAIT).unwrap(), "k2");
        d.take(&["k1".into(), "none".into()]);
        assert_eq!(gone.recv_timeout(WAIT).unwrap(), 7);
    }
}
