//! The commands' side: the app's agent reached, waiting while it is locked
//! or asking the person, then requests and their answers. Never a key on
//! disk: no app, no service
use crate::frame;
use crate::ipc::{self, Stream};
use crate::proto::{Answer, Hello, Request, Service, VERSION};
use serde_json::Value;
use std::io::{IsTerminal, Read, Write};

pub const NOT_RUNNING: &str =
    "Commonty is not running, or programs on this computer may not use it (Settings, Developer settings in the app)";

pub struct Client {
    s: Stream,
    said: Option<String>,
}

impl Client {
    /// Connected for `service`, once the app is unlocked and the person
    /// allowed it; what it waits for is said on standard error
    pub fn connect(service: Service) -> Result<Client, String> {
        Self::connect_with(service).map(|(c, _)| c)
    }

    /// The same, with the app's first answer: the program as it is known,
    /// and the account's username
    pub fn connect_with(service: Service) -> Result<(Client, Value), String> {
        let address = ipc::address().map_err(|e| format!("{NOT_RUNNING} ({e})"))?;
        Self::connect_at(&address, service, std::io::stderr().is_terminal())
    }

    /// The agent at `address`
    pub fn connect_at(address: &std::path::Path, service: Service, interactive: bool) -> Result<(Client, Value), String> {
        Self::hello(address, Hello { version: VERSION, service, interactive, repo: None })
    }

    /// As git's remote helper for `repo` ("owner/name") connects
    pub fn connect_git(repo: &str) -> Result<(Client, Value), String> {
        let address = ipc::address().map_err(|e| format!("{NOT_RUNNING} ({e})"))?;
        let interactive = std::io::stderr().is_terminal();
        Self::hello(&address, Hello { version: VERSION, service: Service::Git, interactive, repo: Some(repo.into()) })
    }

    fn hello(address: &std::path::Path, hello: Hello) -> Result<(Client, Value), String> {
        let s = ipc::connect(address).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("not connected: {e}"),
            _ => NOT_RUNNING.to_string(),
        })?;
        let mut c = Client { s, said: None };
        frame::write_json(&mut c.s, &hello).map_err(|_| NOT_RUNNING.to_string())?;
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
                Err(_) => return Err("Commonty ended the connection (locked, or stopped in Developer settings)".into()),
            }
        }
    }

    pub fn call(&mut self, req: &Request) -> Result<Value, String> {
        frame::write_json(&mut self.s, req).map_err(|e| e.to_string())?;
        self.answer()
    }

    /// A request whose bytes follow it: exactly the size it names
    pub fn call_with(&mut self, req: &Request, input: &mut dyn Read) -> Result<Value, String> {
        frame::write_json(&mut self.s, req).map_err(|e| e.to_string())?;
        let size = req.input().unwrap_or(0);
        let sent = frame::send_data(&mut self.s, &mut input.take(size)).map_err(|e| e.to_string())?;
        if sent != size {
            return Err("the input ended early".into());
        }
        self.answer()
    }

    /// The connection itself, after an answer that hands it on
    /// (`computers.connect`): a reader and a writer for threads of their own
    pub fn into_halves(self) -> Result<crate::ipc::Halves, String> {
        self.s.halves().map_err(|e| e.to_string())
    }

    /// The bytes that follow an answer, into `to`, at most `most`
    pub fn take(&mut self, to: &mut dyn Write, most: u64) -> Result<u64, String> {
        frame::take_data(&mut self.s, to, most).map_err(|_| "Commonty ended the connection".to_string())
    }
}
