//! A proof, not a part of the app (docs/design/extension.md, Proved): a
//! browser's extension reaches the app's own agent through native messaging,
//! and the agent knows the browser itself, from the kernel, as the program.
//!
//! As `browser_proof app <socket> <this file>`: a stand-in app with made-up
//! answers on the real agent; "lock", "unlock", "allow" and "deny" on its
//! input, what a person would see on its output. Started by a browser
//! (argument: the extension's origin): the host, which carries one message
//! at a time and keeps nothing. No account, no key, no change to what a
//! program may ask: it asks for the list of files.
//! Run by tests/extension/native.mjs
use commonty_agent::client::Client;
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Request, Risk, Service};
use commonty_agent::server::{Backend, Question, Reply, Server};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;

/// The most one message from the browser may be: ours are a few hundred bytes
const MOST: usize = 256 << 10;

struct StandIn {
    open: AtomicBool,
    epoch: AtomicU64,
    allow: AtomicBool,
}

impl Backend for StandIn {
    fn session(&self) -> Option<u64> {
        self.open.load(SeqCst).then(|| self.epoch.load(SeqCst))
    }
    fn show_unlock(&self) {
        println!("unlock window");
    }
    fn ask(&self, q: &Question) -> bool {
        println!("asked {}", json!({ "path": q.program().path, "words": q.words() }));
        self.allow.load(SeqCst)
    }
    fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        match req {
            Request::FilesList { .. } => Ok(Reply::Json(json!({ "files": ["made-up.txt"] }))),
            _ => Err("not in this proof".into()),
        }
    }
}

fn app(socket: &Path, host: PathBuf) -> io::Result<()> {
    // the host is passed over as the app's own commands are, so that the
    // program is the browser that started it
    peer::init_known(Known::system().with([host]));
    let b = Arc::new(StandIn { open: AtomicBool::new(false), epoch: AtomicU64::new(1), allow: AtomicBool::new(true) });
    let tmp = socket.with_extension("tmp");
    let server = Server::start(b.clone(), Listener::bind(socket)?, &tmp);
    println!("ready");
    for line in io::stdin().lock().lines() {
        match line?.as_str() {
            "lock" => {
                b.open.store(false, SeqCst);
                server.locked();
            }
            "unlock" => {
                b.epoch.fetch_add(1, SeqCst);
                b.open.store(true, SeqCst);
            }
            "allow" => b.allow.store(true, SeqCst),
            "deny" => b.allow.store(false, SeqCst),
            _ => break,
        }
        println!("done");
    }
    server.stop();
    Ok(())
}

fn message(r: &mut dyn Read) -> Option<Value> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n).ok()?;
    let n = u32::from_ne_bytes(n) as usize;
    if n > MOST {
        return None;
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b).ok()?;
    serde_json::from_slice(&b).ok()
}

fn host() {
    let (mut r, mut w) = (io::stdin().lock(), io::stdout().lock());
    let mut client: Option<Client> = None;
    while let Some(m) = message(&mut r) {
        // one of the agent's own requests, or nothing leaves
        let done = commonty_agent::proto::parse(m["ask"].to_string().as_bytes()).and_then(|req| {
            // a connection the app ended by locking is made again, once
            if let Some(v) = client.as_mut().and_then(|c| c.call(&req).ok()) {
                return Ok(v);
            }
            client = None;
            let socket = commonty_agent::ipc::address().map_err(|e| e.to_string())?;
            let (mut c, _) = Client::connect_at(&socket, Service::Files, m["person"] == true)?;
            let v = c.call(&req)?;
            client = Some(c);
            Ok(v)
        });
        let v = match done {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "error": e }),
        };
        let b = v.to_string();
        let sent = w.write_all(&(b.len() as u32).to_ne_bytes()).and_then(|()| w.write_all(b.as_bytes())).and_then(|()| w.flush());
        if sent.is_err() {
            return;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ours = std::env::var("PROOF_ORIGIN").unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("app") if args.len() == 3 => {
            if let Err(e) = app(Path::new(&args[1]), PathBuf::from(&args[2])) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Some(origin) if !ours.is_empty() && origin == ours => host(),
        _ => {
            eprintln!("not started by Commonty's extension");
            std::process::exit(2);
        }
    }
}
