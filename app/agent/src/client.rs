//! The commands' side: the app's agent reached, waiting while it is locked
//! or asking the person, then requests and their answers. Nothing of ours is
//! kept on disk: no app, no service. With a limited key in the environment,
//! `commonty git` asks by it instead (keyed.rs)
use crate::frame;
use crate::ipc::{self, Stream};
use crate::keyed;
use crate::proto::{Answer, Hello, Request, Service, VERSION};
use serde_json::Value;
use std::io::{IsTerminal, Read, Write};

pub const NOT_RUNNING: &str =
    "Commonty is not running, or programs on this computer may not use it (Settings, Developer settings in the app)";

pub struct Client {
    s: Way,
    said: Option<String>,
    ended: bool,
}

// the app's own socket, or a limited key's requests one at a time
enum Way {
    App(Stream),
    Key { address: String, key: String, answer: Box<dyn Read + Send> },
}

impl Read for Way {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Way::App(s) => s.read(b),
            Way::Key { answer, .. } => answer.read(b),
        }
    }
}

impl Client {
    /// Connected for `service`, once the app is unlocked and the person
    /// allowed it; what it waits for is said on standard error
    pub fn connect(service: Service) -> Result<Client, String> {
        if service == Service::Git {
            if let Ok(key) = std::env::var(keyed::KEY) {
                let address = std::env::var(keyed::ADDRESS).map_err(|_| format!("set {} too, as Settings, API keys shows it", keyed::ADDRESS))?;
                return Ok(Client::keyed(address, key));
            }
        }
        Self::connect_with(service).map(|(c, _)| c)
    }

    /// Asking by a limited key, `<id>:<secret>`, at the app's loopback address
    pub fn keyed(address: String, key: String) -> Client {
        Client { s: Way::Key { address, key, answer: Box::new(std::io::empty()) }, said: None, ended: false }
    }

    /// The same, with the app's first answer: the program as it is known,
    /// and the account's username
    pub fn connect_with(service: Service) -> Result<(Client, Value), String> {
        let address = ipc::address().map_err(|e| format!("{NOT_RUNNING} ({e})"))?;
        Self::connect_at(&address, service, std::io::stderr().is_terminal())
    }

    /// The agent at `address`
    pub fn connect_at(address: &std::path::Path, service: Service, interactive: bool) -> Result<(Client, Value), String> {
        let mut s = ipc::connect(address).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("not connected: {e}"),
            _ => NOT_RUNNING.to_string(),
        })?;
        let hello = Hello { version: VERSION, service, interactive };
        frame::write_json(&mut s, &hello).map_err(|_| NOT_RUNNING.to_string())?;
        let mut c = Client { s: Way::App(s), said: None, ended: false };
        let v = c.answer()?;
        Ok((c, v))
    }

    // the answer, after any waits (each said once)
    fn answer(&mut self) -> Result<Value, String> {
        loop {
            match frame::read_answer(&mut self.s) {
                Ok(Answer::Wait(m)) => {
                    if self.said.as_deref() != Some(m.as_str()) {
                        eprintln!("commonty: {m}");
                        self.said = Some(m);
                    }
                }
                Ok(Answer::Ok(v)) => {
                    self.said = None;
                    return Ok(v);
                }
                Ok(Answer::Error(e)) => return Err(e),
                Err(_) => {
                    self.ended = true;
                    return Err("Commonty ended the connection (locked, or stopped in Developer settings)".into());
                }
            }
        }
    }

    /// Whether the app ended the connection: what was asked got no answer
    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn call(&mut self, req: &Request) -> Result<Value, String> {
        // (a key's request that cannot be sent is no ended connection: nothing was kept open)
        let kept = matches!(self.s, Way::App(_));
        self.send(|w| frame::write_json(w, req).map_err(|e| e.to_string())).inspect_err(|_| self.ended = kept)?;
        self.answer()
    }

    /// A request whose bytes follow it: exactly the size it names
    pub fn call_with(&mut self, req: &Request, input: &mut dyn Read) -> Result<Value, String> {
        self.send(|w| {
            frame::write_json(w, req).map_err(|e| e.to_string())?;
            let size = req.input().unwrap_or(0);
            let sent = frame::send_data(w, &mut input.take(size)).map_err(|e| e.to_string())?;
            if sent != size {
                return Err("the input ended early".into());
            }
            Ok(())
        })?;
        self.answer()
    }

    // one request, on the socket or as an exchange of its own
    fn send(&mut self, frames: impl FnOnce(&mut dyn Write) -> Result<(), String>) -> Result<(), String> {
        match &mut self.s {
            Way::App(s) => frames(s),
            Way::Key { address, key, answer } => {
                *answer = keyed::send(address, key, frames)?;
                Ok(())
            }
        }
    }

    /// The connection itself, after an answer that hands it on
    /// (`computers.connect`): a reader and a writer for threads of their own
    pub fn into_halves(self) -> Result<crate::ipc::Halves, String> {
        match self.s {
            Way::App(s) => s.halves().map_err(|e| e.to_string()),
            Way::Key { .. } => Err("a key cannot do this".into()),
        }
    }

    /// The bytes that follow an answer, into `to`, at most `most`
    pub fn take(&mut self, to: &mut dyn Write, most: u64) -> Result<u64, String> {
        frame::take_data(&mut self.s, to, most).map_err(|_| "Commonty ended the connection".to_string())
    }
}
