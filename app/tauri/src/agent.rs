//! Developer settings (docs/design/agent.md): the app as the agent that
//! programs on this computer use. Off by default; turned on with the PIN,
//! which puts the commands on PATH and opens the door (commonty_agent's
//! server). The app answers each request itself, with its own client, and
//! asks the person in its window. Locking ends everything
use crate::device::Device;
use commonty_agent::proto::{Grant, Request, Risk, Service};
use commonty_agent::peer::Program;
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_agent::{install, ipc};
use commonty_app_core::commands::{Mail, MailFilter};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// How long a question waits for the person before it is Deny
const ASK_FOR: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Asking {
    queue: VecDeque<(u64, Question)>,
    answers: BTreeMap<u64, bool>,
    // what an Allow for Photos chose, by question, then by program
    chosen: BTreeMap<u64, Grant>,
    granted: BTreeMap<String, Grant>,
}

/// The app's agent: the door while it is on, and the questions waiting
#[derive(Default)]
pub struct Agent {
    server: Mutex<Option<Arc<Server>>>,
    asking: Mutex<Asking>,
    answered: Condvar,
    next: AtomicU64,
    // names a command could not take on PATH: a file the app did not put there
    left: Mutex<Vec<String>>,
    // every question put, in its own words (the agent test counts them)
    history: Mutex<Vec<String>>,
    // the key the kept Allows are sealed under, for the sitting it was opened in
    kept_key: Mutex<Option<(u64, zeroize::Zeroizing<[u8; 32]>)>>,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page told something changed: a question, the programs list, the lock
fn tell(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
    }
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        #[cfg(desktop)]
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

struct AppBackend {
    app: AppHandle,
}

impl Backend for AppBackend {
    fn session(&self) -> Option<u64> {
        self.app.state::<Device>().session()
    }

    fn show_unlock(&self) {
        show(&self.app);
        tell(&self.app);
    }

    fn ask(&self, q: &Question) -> bool {
        let agent = self.app.state::<Agent>();
        let device = self.app.state::<Device>();
        let Some(session) = device.session() else { return false };
        let id = agent.next.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut h = guard(&agent.history);
            h.push(q.words());
            let over = h.len().saturating_sub(200);
            h.drain(..over);
        }
        let first = {
            let mut a = guard(&agent.asking);
            a.queue.push_back((id, q.clone()));
            a.queue.len() == 1
        };
        // forward only for the first question showing: more waiting never
        // pull the window to the front again and again
        if first {
            show(&self.app);
        }
        tell(&self.app);
        let started = Instant::now();
        let mut a = guard(&agent.asking);
        let answer = loop {
            if let Some(yes) = a.answers.remove(&id) {
                break yes;
            }
            if started.elapsed() > ASK_FOR || device.session() != Some(session) {
                break false;
            }
            a = agent.answered.wait_timeout(a, Duration::from_millis(250)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        };
        a.queue.retain(|(i, _)| *i != id);
        if let Some(g) = a.chosen.remove(&id) {
            a.granted.insert(q.program().key(), g);
        }
        drop(a);
        tell(&self.app);
        answer
    }

    fn grant_for(&self, q: &Question) -> Grant {
        let agent = self.app.state::<Agent>();
        let mut a = guard(&agent.asking);
        // allowed again: its count of originals starts again
        crate::photos_agent::originals().allowed(&q.program().key());
        a.granted.remove(&q.program().key()).unwrap_or_else(Grant::read_only)
    }

    fn serve_photos(&self, req: Request, program: &commonty_agent::peer::Program, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.app.state::<Device>().photos_agent(req, &program.key(), grant, input, confirm)
    }

    fn serve(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        let device = self.app.state::<Device>();
        match req.service() {
            Service::Git => {
                if let Request::GitAt { owner, request } = req {
                    return device.shared_git_agent(&owner, *request, input, confirm);
                }
                let me = self.username().ok_or("this device is not signed in to an account")?;
                let local = crate::git::local(&device.dir.join("git"), &me);
                let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
                    device.with_client_mut(|c| {
                        f(c);
                        Ok(())
                    })
                };
                commonty_git::serve::handle(&with, &local, req, input, confirm)
            }
            Service::Files => files(&device, req, input),
            Service::Mail => mail(&device, req),
            Service::Photos => Err("Photos is answered within its grant".into()),
            Service::Computers => device.computers_agent(req),
        }
    }

    fn remembered(&self, p: &Program, s: Service) -> Option<Option<Grant>> {
        let kept = Kept::read(&self.app)?;
        kept.programs.into_iter().find(|k| k.is(p))?.services.remove(&s)
    }

    fn remember(&self, p: &Program, s: Service, g: Option<&Grant>) {
        let Some(mut kept) = Kept::read(&self.app) else { return };
        match kept.programs.iter_mut().find(|k| k.is(p)) {
            Some(k) => {
                k.services.insert(s, g.cloned());
            }
            None => {
                if kept.programs.len() >= MOST_KEPT {
                    kept.programs.remove(0);
                }
                kept.programs.push(KeptProgram { path: p.path.clone(), digest: p.digest.clone(), services: BTreeMap::from([(s, g.cloned())]) });
            }
        }
        if let Err(e) = kept.write(&self.app) {
            eprintln!("developer settings: the Allow not kept: {e}");
        }
    }

    fn forget(&self, key: &str) -> bool {
        let Some(mut kept) = Kept::read(&self.app) else { return false };
        let before = kept.programs.len();
        kept.programs.retain(|k| k.program().key() != key);
        before != kept.programs.len() && kept.write(&self.app).is_ok()
    }

    fn changed(&self) {
        tell(&self.app);
    }

    fn username(&self) -> Option<String> {
        self.app.state::<Device>().bound().filter(|b| !b.joining).map(|b| b.username)
    }
}

/// Programs remembered at once: the oldest goes first
const MOST_KEPT: usize = 100;

/// An Allow kept past the lock (agent.md, Remembered), for a program known
/// by its file and bytes; a program known by its process is never kept
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct KeptProgram {
    path: std::path::PathBuf,
    digest: String,
    /// each service allowed, with what Photos was allowed
    services: BTreeMap<Service, Option<Grant>>,
}

impl KeptProgram {
    fn program(&self) -> Program {
        Program { path: self.path.clone(), digest: self.digest.clone(), process: None }
    }
    fn is(&self, p: &Program) -> bool {
        p.process.is_none() && !p.digest.is_empty() && p.path == self.path && p.digest == self.digest
    }
}

/// The kept Allows, on this device alone (`agent/kept`), with a MAC under a
/// key sealed to the device key: a program of this user that writes the
/// file cannot add itself, and nothing is read while the app is locked
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Kept {
    programs: Vec<KeptProgram>,
}

const KEPT_MAC: &str = "commonty agent kept allows v1";

impl Kept {
    fn dir(app: &AppHandle) -> std::path::PathBuf {
        app.state::<Device>().dir.join("agent")
    }

    // the MAC key, opened with the device key once a sitting
    fn key(app: &AppHandle) -> Option<zeroize::Zeroizing<[u8; 32]>> {
        let device = app.state::<Device>();
        let agent = app.state::<Agent>();
        let epoch = device.session()?;
        let mut held = guard(&agent.kept_key);
        if let Some((e, k)) = held.as_ref() {
            if *e == epoch {
                return Some(k.clone());
            }
        }
        let dir = Self::dir(app);
        let device_key = device.with_client(|c| Ok(c.device_key())).ok()?;
        let key: zeroize::Zeroizing<[u8; 32]> = match std::fs::read(dir.join("key.sealed")) {
            Ok(b) => {
                let open = zeroize::Zeroizing::new(device_key.unseal(&b).ok()?);
                zeroize::Zeroizing::new(open.as_slice().try_into().ok()?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let k: [u8; 32] = commonty_storage::crypto::random_bytes().ok()?;
                let sealed = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).ok()?;
                commonty_agent::server::private_dir(&dir).ok()?;
                commonty_storage::boxes::atomic_write(&dir, "key.sealed", &sealed, None).ok()?;
                zeroize::Zeroizing::new(k)
            }
            Err(_) => return None,
        };
        *held = Some((epoch, key.clone()));
        Some(key)
    }

    fn mac(key: &[u8; 32], body: &[u8]) -> String {
        let k = blake3::derive_key(KEPT_MAC, key);
        blake3::keyed_hash(&k, body).to_hex().to_string()
    }

    /// None while locked or when the device key will not open; a file that
    /// does not check is nothing kept
    fn read(app: &AppHandle) -> Option<Kept> {
        let key = Self::key(app)?;
        let Ok(b) = std::fs::read(Self::dir(app).join("kept")) else { return Some(Kept::default()) };
        let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        let body = v["programs"].to_string();
        let ok = v["mac"].as_str().is_some_and(|m| m == Self::mac(&key, body.as_bytes()));
        if !ok {
            eprintln!("developer settings: the kept Allows do not check; none kept");
            return Some(Kept::default());
        }
        let programs: Vec<KeptProgram> = serde_json::from_value(v["programs"].clone()).unwrap_or_default();
        Some(Kept { programs })
    }

    fn write(&self, app: &AppHandle) -> Result<(), String> {
        let key = Self::key(app).ok_or("locked")?;
        let programs = serde_json::to_value(&self.programs).map_err(|e| e.to_string())?;
        let mac = Self::mac(&key, programs.to_string().as_bytes());
        let dir = Self::dir(app);
        commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
        let body = serde_json::to_vec(&json!({ "programs": programs, "mac": mac })).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, "kept", &body, None).map_err(|e| e.to_string())
    }

    /// Developer settings' rows for programs kept but not yet seen this sitting
    fn rows(app: &AppHandle) -> Vec<commonty_agent::gate::Row> {
        Self::read(app).map(|k| k.programs).unwrap_or_default().iter().map(|k| {
            let p = k.program();
            commonty_agent::gate::Row {
                key: p.key(), name: p.name(), path: p.shown_path(),
                services: k.services.keys().map(|s| s.name().to_string()).collect(),
                last: 0, allowed: false, remembered: true,
                photos: k.services.get(&Service::Photos).cloned().flatten().map(|g| g.words()),
            }
        }).collect()
    }
}

// what Files may name: never the inbox's or the repositories' own files
fn listable(name: &str) -> bool {
    !(name.starts_with("mail/") || name.starts_with("git/"))
}

fn files(device: &Device, req: Request, input: Option<&Path>) -> Result<Reply, String> {
    match req {
        Request::FilesList { prefix } => {
            let list = device.with_client(|c| {
                Ok(c.list()
                    .into_iter()
                    .filter(|l| listable(&l.name) && prefix.as_deref().is_none_or(|p| l.name.starts_with(p)))
                    .map(|l| json!({ "name": l.name, "size": l.size, "time": l.time }))
                    .collect::<Vec<_>>())
            })?;
            Ok(Reply::Json(Value::Array(list)))
        }
        Request::FilesGet { name } => {
            let bytes = device.with_client(|c| c.get(&name).map_err(|e| e.to_string()))?;
            let size = bytes.len();
            Ok(Reply::Then(json!({ "size": size }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]))
        }
        Request::FilesPut { name, .. } => {
            let file = input.ok_or("no bytes came")?;
            device.with_client_mut(|c| {
                let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
                c.put_reader(&name, f).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })?;
            Ok(Reply::Json(Value::Null))
        }
        Request::FilesDelete { name } => {
            device.with_client_mut(|c| {
                c.resolve(&name).map_err(|_| format!("{name}: no such file"))?;
                c.delete(&name).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })?;
            Ok(Reply::Json(Value::Null))
        }
        _ => Err("not a files request".into()),
    }
}

fn mail(device: &Device, req: Request) -> Result<Reply, String> {
    match req {
        Request::MailList { unread, sent, spam, label, text, limit } => {
            let filter = MailFilter { unread, sent, spam, label, text, ..Default::default() };
            let mut v = device.mail(&Mail::List { filter })?;
            if let (Some(n), Some(list)) = (limit, v["entries"].as_array_mut()) {
                list.truncate(n as usize);
            }
            Ok(Reply::Json(json!({ "entries": v["entries"].take(), "unread": v["unread"].take() })))
        }
        Request::MailRead { id } => {
            let v = device.mail(&Mail::Open { id })?;
            let names: Vec<Value> = v["attachments"].as_array().into_iter().flatten().map(|a| json!({ "name": a["name"] })).collect();
            Ok(Reply::Json(json!({ "entry": v["entry"], "text": v["text"], "attachments": names })))
        }
        // never the files the window has attached to its own draft
        Request::MailSend { to, subject, body, confirm } => device.send_plain(&to, &subject, &body, confirm.as_deref()).map(Reply::Json),
        _ => Err("not a mail request".into()),
    }
}

impl Agent {
    /// The door opened (the setting is on): at the app's start, and when
    /// turned on
    fn open(&self, app: &AppHandle) -> Result<(), String> {
        if !cfg!(desktop) {
            return Err("programs on a phone cannot use Commonty".into());
        }
        let mut s = guard(&self.server);
        if s.is_some() {
            return Ok(());
        }
        let address = ipc::default_address().map_err(|e| e.to_string())?;
        let listener = ipc::Listener::bind(&address).map_err(|e| format!("{}: {e}", address.display()))?;
        let tmp = app.state::<Device>().dir.join("agent-tmp");
        *s = Some(Server::start(Arc::new(AppBackend { app: app.clone() }), listener, &tmp));
        Ok(())
    }

    fn close(&self) {
        if let Some(s) = guard(&self.server).take() {
            s.stop();
        }
        let mut a = guard(&self.asking);
        a.queue.clear();
        drop(a);
        self.answered.notify_all();
    }

    fn put_commands(&self) -> Result<install::Installed, String> {
        let from = install::source_dir().ok_or("this build of the app carries no commands to put on PATH")?;
        let to = install::bin_dir().map_err(|e| e.to_string())?;
        let home = install::home().map_err(|e| e.to_string())?;
        let done = install::install(&from, &to, &home).map_err(|e| format!("{}: {e}", to.display()))?;
        *guard(&self.left) = done.left.clone();
        Ok(done)
    }

    /// What Developer settings shows
    pub fn state(&self, app: &AppHandle) -> Value {
        let device = app.state::<Device>();
        let mut rows = guard(&self.server).as_ref().map(|s| s.rows()).unwrap_or_default();
        // kept Allows show while the app can read them (unlocked, the setting on)
        if device.settings().developer {
            for k in Kept::rows(app) {
                match rows.iter_mut().find(|r| r.key == k.key) {
                    Some(r) => r.remembered = true,
                    None => rows.push(k),
                }
            }
        }
        let question = guard(&self.asking).queue.front().map(|(id, q)| {
            let photos = matches!(q, Question::Use { service: Service::Photos, .. });
            // for Photos the person chooses how much: these albums to choose from
            let albums = if photos { device.photos_album_names() } else { Vec::new() };
            json!({ "id": id, "words": q.words(), "path": q.program().shown_path(),
                    "risk": matches!(q, Question::Risk { .. }), "photos": photos, "albums": albums })
        });
        json!({
            "on": device.settings().developer,
            "programs": rows,
            "question": question,
            "left": *guard(&self.left),
        })
    }

    /// Every question put since the app started
    pub fn asked(&self) -> Vec<String> {
        guard(&self.history).clone()
    }

    pub fn answer(&self, id: u64, allow: bool, grant: Option<Grant>) {
        let mut a = guard(&self.asking);
        if a.queue.iter().any(|(i, _)| *i == id) {
            a.answers.insert(id, allow);
            if let (true, Some(g)) = (allow, grant) {
                a.chosen.insert(id, g);
            }
        }
        drop(a);
        self.answered.notify_all();
    }

    pub fn stop(&self, key: &str) -> bool {
        guard(&self.server).as_ref().is_some_and(|s| s.stop_program(key))
    }
}

/// At the app's start: with the setting on, the commands put back as this
/// version has them (an update) and the door opened
pub fn start(app: &AppHandle) {
    // A restored settings file must not enable the desktop agent on a phone.
    if !cfg!(desktop) {
        return;
    }
    let device = app.state::<Device>();
    if !device.settings().developer {
        return;
    }
    let agent = app.state::<Agent>();
    if let Err(e) = agent.put_commands() {
        eprintln!("developer settings: the commands not put back: {e}");
    }
    if let Err(e) = agent.open(app) {
        eprintln!("developer settings: no agent: {e}");
    }
}

/// Turned on: the person again (the PIN), the commands on PATH, git-lfs's
/// filters for the user, the door open, the setting kept
pub fn turn_on(app: &AppHandle, pin: Option<&str>) -> Result<Value, String> {
    if !cfg!(desktop) {
        return Err("programs on a phone cannot use Commonty".into());
    }
    let device = app.state::<Device>();
    let me = device.with_client(|c| Ok(c.device_key().public()))?;
    crate::devkey::confirm(device.store.as_ref(), pin.filter(|p| !p.is_empty()), &me)?;
    let agent = app.state::<Agent>();
    agent.put_commands()?;
    commonty_git::lfs::install();
    agent.open(app)?;
    device.set_developer(true)?;
    Ok(agent.state(app))
}

/// Turned off: the door closed, every program cut off, the commands and the
/// PATH lines the app put there taken away
pub fn turn_off(app: &AppHandle) -> Result<Value, String> {
    let device = app.state::<Device>();
    let agent = app.state::<Agent>();
    agent.close();
    // nothing kept for when it is turned on again: every program is asked anew
    if let Err(e) = Kept::default().write(app) {
        eprintln!("developer settings: the kept Allows not cleared: {e}");
    }
    device.set_developer(false)?;
    let to = install::bin_dir().map_err(|e| e.to_string())?;
    let home = install::home().map_err(|e| e.to_string())?;
    install::uninstall(&to, &home).map_err(|e| e.to_string())?;
    Ok(agent.state(app))
}
