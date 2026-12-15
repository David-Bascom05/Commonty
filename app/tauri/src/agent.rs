//! Developer settings (docs/design/agent.md): the app as the agent that
//! programs on this computer use. Off by default; turned on with the PIN,
//! which puts the commands on PATH and opens the door (commonty_agent's
//! server). The app answers each request itself, with its own client, and
//! asks the person in its window. Locking ends everything
use crate::agent_kept;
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
    // the kept Allows (agent_kept.rs), one change at a time
    kept: agent_kept::Kept,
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
        self.app.state::<Agent>().kept.remembered(&AppKeep(&self.app), p, s)
    }

    fn remember(&self, p: &Program, s: Service, g: Option<&Grant>) {
        if let Err(e) = self.app.state::<Agent>().kept.remember(&AppKeep(&self.app), p, s, g) {
            eprintln!("developer settings: the Allow not kept: {e}");
        }
    }

    fn forget(&self, key: &str) -> Result<bool, String> {
        self.app.state::<Agent>().kept.forget(&AppKeep(&self.app), key)
    }

    fn changed(&self) {
        tell(&self.app);
    }

    fn username(&self) -> Option<String> {
        self.app.state::<Device>().bound().filter(|b| !b.joining).map(|b| b.username)
    }
}

/// The kept Allows' place on this device (agent_kept.rs): the MAC key
/// sealed to the device key, opened once a sitting, and the generation in
/// the account's sealed storage, under a name of this device's own
struct AppKeep<'a>(&'a AppHandle);

impl AppKeep<'_> {
    fn name(&self) -> Result<String, String> {
        let me = self.0.state::<Device>().with_client(|c| Ok(c.device_key().public()))?;
        Ok(format!(".commonty/agent/{}", &blake3::hash(&me).to_hex()[..32]))
    }
}

impl AppKeep<'_> {
    // this device's high-water mark: None before one was written; one that
    // does not check is an error
    fn high(&self) -> Result<Option<u64>, String> {
        use agent_kept::Keep;
        match std::fs::read_to_string(self.dir().join("generation")) {
            Ok(b) => agent_kept::high_read(&*self.key()?, &b).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl agent_kept::Keep for AppKeep<'_> {
    fn dir(&self) -> std::path::PathBuf {
        self.0.state::<Device>().dir.join("agent")
    }

    fn key(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        let device = self.0.state::<Device>();
        let agent = self.0.state::<Agent>();
        let epoch = device.session().ok_or("locked")?;
        let mut held = guard(&agent.kept_key);
        if let Some((e, k)) = held.as_ref() {
            if *e == epoch {
                return Ok(k.clone());
            }
        }
        let dir = self.dir();
        let device_key = device.with_client(|c| Ok(c.device_key()))?;
        let key: zeroize::Zeroizing<[u8; 32]> = match std::fs::read(dir.join("key.sealed")) {
            Ok(b) => {
                let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
                zeroize::Zeroizing::new(open.as_slice().try_into().map_err(|_| "a damaged key")?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
                let sealed = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
                commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
                commonty_storage::boxes::atomic_write(&dir, "key.sealed", &sealed, None).map_err(|e| e.to_string())?;
                zeroize::Zeroizing::new(k)
            }
            Err(e) => return Err(e.to_string()),
        };
        *held = Some((epoch, key.clone()));
        Ok(key)
    }

    // in the account's storage, so a copy of this device's files put back
    // does not lower it; checked against this device's own high-water mark,
    // so a storage answer that went back or went missing is refused
    fn generation(&self) -> Result<u64, String> {
        let name = self.name()?;
        let stored = self.0.state::<Device>().with_client(|c| match c.resolve(&name) {
            Ok(_) => {
                let b = c.get(&name).map_err(|e| e.to_string())?;
                String::from_utf8_lossy(&b).trim().parse().map(Some).map_err(|_| "a damaged generation".to_string())
            }
            Err(commonty_storage::Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        });
        agent_kept::checked_generation(stored, self.high()?)
    }

    fn raise(&self) -> Result<u64, String> {
        let name = self.name()?;
        let next = self.generation()?.checked_add(1).ok_or("no generation left")?;
        self.0.state::<Device>().with_client_mut(|c| {
            c.put(&name, next.to_string().as_bytes()).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })?;
        let key = self.key()?;
        commonty_storage::boxes::atomic_write(&self.dir(), "generation", agent_kept::high_body(&key, next).as_bytes(), None)
            .map_err(|e| e.to_string())?;
        Ok(next)
    }
}

// what Files may name: never the inbox's or the repositories' own files
fn listable(name: &str) -> bool {
    !(name.starts_with("mail/") || name.starts_with("git/") || name.starts_with(commonty_app_core::apps::FOLDER))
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
            for k in self.kept.rows(&AppKeep(app)) {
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

    /// Stop beside a program: cut off and forgotten. Fails closed (agent_kept.rs):
    /// an error is said, and forgotten from the kept list even with no door open
    pub fn stop(&self, app: &AppHandle, key: &str) -> Result<bool, String> {
        let server = guard(&self.server).clone();
        match server {
            Some(s) => s.stop_program(key),
            None => self.kept.forget(&AppKeep(app), key),
        }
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
    // nothing kept for when it is turned on again: every program is asked
    // anew. Not turned off while that cannot be made sure
    agent.kept.clear(&AppKeep(app)).map_err(|e| format!("Developer settings stayed on: the remembered programs could not be cleared ({e}); try again"))?;
    agent.close();
    device.set_developer(false)?;
    let to = install::bin_dir().map_err(|e| e.to_string())?;
    let home = install::home().map_err(|e| e.to_string())?;
    install::uninstall(&to, &home).map_err(|e| e.to_string())?;
    Ok(agent.state(app))
}
