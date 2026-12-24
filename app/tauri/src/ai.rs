//! Commonty AI in the app (docs/design/ai.md): the chat screen's calls,
//! Settings, AI (where AI runs, each service's routes, provider keys, app
//! keys), and the answers themselves, streamed to the window as they come.
//! Everything kept is a sealed file in the member's own storage under
//! `.commonty/ai/` (Files never shows it, no program's files request
//! reaches it): the settings, the keys, the app keys, and each chat's
//! records. A provider key is read only here, sent only to its provider
//! from this device, and never to the window, a box or a log.
use crate::device::{now, Device};
use commonty_ai::chat::{self, Chat, Meta, Record};
use commonty_ai::keep::{self, Loaded};
use commonty_ai::engine::{self, Ask, Ran, Runner};
use commonty_ai::openai::{self, AppKey};
use commonty_ai::provider::{self, Http, Key, Request};
use commonty_ai::route::{Candidate, Limit, Route, ServiceRoutes, Settings, Where};
use commonty_ai::attest::Proof;
use commonty_ai::runtime::backend::{Done, Event, Flow, Job, Limits, Message, Part, Role};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::BufRead;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub const SETTINGS: &str = ".commonty/ai/settings";
pub const KEYS: &str = ".commonty/ai/keys";
pub const APPS: &str = ".commonty/ai/apps";
/// pictures a message may carry, and their size
const MOST_IMAGES: usize = 8;
const MOST_IMAGE: usize = 8 * 1024 * 1024;
const MOST_TEXT: usize = 256 * 1024;

/// The answers under way, so Stop reaches them
#[derive(Default)]
pub struct Ai {
    stopping: Mutex<HashSet<String>>,
    /// the agent sessions of programs (docs/design/ai.md, Agent), and how far each program has read its events
    pub(crate) sessions: commonty_ai_agent::host::Host,
    cursors: Mutex<std::collections::HashMap<String, usize>>,
    pub(crate) endpoint: Mutex<Option<crate::ai_endpoint::Running>>,
}

/// The Net tool's fetch for an agent session: https only, no redirect followed (so a rule on a
/// domain means the host reached), a bounded body, the page as text. Whether the link is one
/// the rules may judge is checked before this is called (`commonty_ai_agent::net`)
pub struct SessionFetch;

impl commonty_ai_agent::nettool::Fetch for SessionFetch {
    fn get(&mut self, url: &str) -> Result<String, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(30)))
            .user_agent(concat!("commonty-app/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let mut resp = agent.get(url).call().map_err(|e| format!("the page could not be reached: {e}"))?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            return Err(format!("the page moved ({status}); a redirect is not followed, ask for the address it names"));
        }
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::Read::take(resp.body_mut().as_reader(), 1 << 20), &mut text).map_err(|e| format!("the page could not be read as text: {e}"))?;
        if status != 200 {
            return Err(format!("the page answered {status}"));
        }
        Ok(text)
    }
}

/// The HTTPS client providers are reached with: no redirect is followed,
/// so a key never goes to another host; HTTP only to this computer or the
/// home network, and only for a base the member typed
pub struct Https;

impl Http for Https {
    fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
        let (_, plain_ok) = provider::base_ok(&r.url)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(!plain_ok)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(300)))
            .user_agent(concat!("commonty-app/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let fail = |e: ureq::Error| format!("the provider could not be reached: {e}");
        let resp = match (r.method, &r.body) {
            ("GET", _) => {
                let mut q = agent.get(&r.url);
                for (k, v) in &r.headers {
                    q = q.header(k, v);
                }
                q.call().map_err(fail)?
            }
            (_, body) => {
                let mut q = agent.post(&r.url);
                for (k, v) in &r.headers {
                    q = q.header(k, v);
                }
                q.send(body.as_deref().unwrap_or(&[])).map_err(fail)?
            }
        };
        let status = resp.status().as_u16();
        Ok((status, Box::new(std::io::BufReader::new(resp.into_body().into_reader()))))
    }
}

/// Runs a job where the router chose: a provider with the member's key.
/// This device's own models come with the runtime's device backend, boxes
/// with the box route
pub struct AppRunner<'a> {
    pub keys: &'a [Key],
    pub http: &'a dyn Http,
}

impl Runner for AppRunner<'_> {
    fn run(&self, on: &Candidate, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
        match on.route {
            Route::Provider => {
                let key = self.keys.iter().find(|k| k.id == on.name).ok_or("that key was removed")?;
                let (done, id) = provider::run(self.http, key, &on.model, job, out)?;
                let name = provider::provider(&key.provider).map_or("Provider", |p| p.name);
                Ok((done, Ran { provider_model: Some(on.model.clone()), request_id: id, name: Some(name.to_string()), ..Default::default() }))
            }
            _ => Err("this route is not reachable from this device yet".into()),
        }
    }
}

/// The candidates this device can offer: each provider key, for the model asked
pub fn candidates(keys: &[Key], model: &str) -> Vec<Candidate> {
    keys.iter()
        .map(|k| Candidate { route: Route::Provider, name: k.id.clone(), model: model.to_string(), rank: 100, good: true, wait: 1.0, speed: 50.0, proof: Proof::Own })
        .collect()
}

fn tell(app: &AppHandle, detail: &Value) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-ai', {{ detail: {detail} }}));"));
    }
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().map(String::from)
}

/// The copies of one path (two devices that changed it before syncing leave
/// more than one), read, parsed and merged. A path that is not listed is
/// missing; one that is listed and cannot be read is unreadable, never empty.
fn load_path<T>(d: &Device, path: &str, parse: impl Fn(&[u8]) -> Option<T>, merge: impl Fn(T, T) -> T) -> Loaded<T> {
    let copies = d.with_client(|c| {
        c.list().into_iter().filter(|l| l.path == path).map(|l| c.get(&l.name).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>()
    });
    match copies {
        Ok(copies) => keep::load(&copies, parse, merge),
        Err(_) => Loaded::Unreadable,
    }
}

/// What the AI app adds to the device (the device is another crate now)
pub(crate) trait AiDevice {
    fn ai_write(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    fn ai_load_settings(&self) -> Loaded<Settings>;
    fn ai_load_keys(&self) -> Loaded<Vec<Key>>;
    fn ai_load_apps(&self) -> Loaded<Vec<AppKey>>;
    fn ai_load_meta(&self, id: &str) -> Loaded<Meta>;
    fn ai_settings(&self) -> Settings;
    fn ai_keys(&self) -> Vec<Key>;
    fn ai_apps(&self) -> Vec<AppKey>;
    fn ai_keep_apps(&self, keys: &[AppKey]) -> Result<(), String>;
    fn ai_chats(&self) -> Vec<Value>;
    fn ai_chat(&self, id: &str) -> Result<Chat, String>;
    fn ai_meta(&self, id: &str) -> Meta;
    fn ai(&self, app: &AppHandle, action: &Value) -> Result<Value, String>;
    fn ai_send(&self, app: &AppHandle, action: &Value) -> Result<Value, String>;
    /// A request from a program over the agent socket (docs/design/ai.md, Commonty SDK)
    fn ai_agent(&self, app: &AppHandle, req: commonty_agent::proto::Request) -> Result<commonty_agent::server::Reply, String>;
}

impl AiDevice for Device {
    fn ai_load_settings(&self) -> Loaded<Settings> {
        load_path(self, SETTINGS, |b| serde_json::from_slice::<Settings>(b).ok().map(Settings::clean), |a, b| Settings::merge(&a, &b))
    }

    fn ai_load_keys(&self) -> Loaded<Vec<Key>> {
        load_path(self, KEYS, |b| serde_json::from_slice(b).ok(), keep::merge_provider_keys)
    }

    fn ai_load_apps(&self) -> Loaded<Vec<AppKey>> {
        load_path(self, APPS, |b| serde_json::from_slice(b).ok(), |a: Vec<AppKey>, b: Vec<AppKey>| openai::merge_keys(&a, &b))
    }

    fn ai_load_meta(&self, id: &str) -> Loaded<Meta> {
        match chat::meta_path(id) {
            Some(p) => load_path(self, &p, Meta::parse, |a, b| Meta::merge(&a, &b)),
            None => Loaded::Unreadable,
        }
    }

    fn ai_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.with_client_lent(|c| {
            c.put(path, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn ai_settings(&self) -> Settings {
        self.ai_load_settings().for_view(Settings::default())
    }

    fn ai_keys(&self) -> Vec<Key> {
        self.ai_load_keys().for_view(Vec::new()).into_iter().filter(|k| k.removed.is_none()).collect()
    }

    fn ai_apps(&self) -> Vec<AppKey> {
        self.ai_load_apps().for_view(Vec::new())
    }

    fn ai_keep_apps(&self, keys: &[AppKey]) -> Result<(), String> {
        let merged = openai::merge_keys(&self.ai_load_apps().for_write(Vec::new())?, keys);
        self.ai_write(APPS, &serde_json::to_vec(&merged).map_err(|e| e.to_string())?)
    }

    fn ai_chats(&self) -> Vec<Value> {
        let metas: Vec<(String, Vec<u8>)> = self
            .with_client(|c| {
                Ok(c.list()
                    .into_iter()
                    .filter(|l| l.path.starts_with(chat::FOLDER) && l.path.ends_with("/meta") && !l.conflict)
                    .filter_map(|l| Some((l.path.clone(), c.get(&l.path).ok()?)))
                    .collect())
            })
            .unwrap_or_default();
        let mut out: Vec<(u64, Value)> = metas
            .into_iter()
            .filter_map(|(path, b)| {
                let id = path.strip_prefix(chat::FOLDER)?.strip_suffix("/meta")?.to_string();
                let m = Meta::parse(&b)?;
                chat::id_ok(&id).then(|| (m.at, json!({ "id": id, "title": m.title, "folder": m.folder, "at": m.at, "pin": m.pin })))
            })
            .collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.0));
        out.into_iter().map(|(_, v)| v).collect()
    }

    fn ai_chat(&self, id: &str) -> Result<Chat, String> {
        let folder = chat::chat_folder(id).ok_or("not a chat")?;
        self.with_client(|c| {
            let mut ch = Chat::default();
            for l in c.list().into_iter().filter(|l| l.path.starts_with(&folder) && !l.path.ends_with("/meta")) {
                // a record that cannot be read is an error, not a shorter chat: sending on a
                // partial history would answer from, and branch off, the wrong thing
                let bytes = c.get(&l.name).map_err(|e| e.to_string())?;
                let r = Record::parse(&bytes).ok_or("a message in this chat cannot be read")?;
                if l.path.ends_with(&r.id) {
                    ch.add(r);
                }
            }
            Ok(ch)
        })
    }

    fn ai_meta(&self, id: &str) -> Meta {
        self.ai_load_meta(id).for_view(Meta::default())
    }

    /// The window's `ai` command
    fn ai(&self, app: &AppHandle, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("state") => {
                let ai = app.state::<Ai>();
                let ep = ai.endpoint.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.port);
                Ok(json!({
                    "settings": self.ai_settings(),
                    "keys": self.ai_keys().iter().map(Key::view).collect::<Vec<_>>(),
                    "apps": self.ai_apps().iter().filter(|k| k.revoked.is_none()).map(app_view).collect::<Vec<_>>(),
                    "providers": provider::PROVIDERS.iter().map(|p| json!({ "id": p.id, "name": p.name, "custom": p.base.is_empty() })).collect::<Vec<_>>(),
                    "services": commonty_ai::route::SERVICES,
                    "library": commonty_ai::connectors::Library::builtin().listed().collect::<Vec<_>>(),
                    "endpoint": { "offered": crate::ai_endpoint::OFFERED, "port": ep },
                }))
            }
            Some("set") => {
                let mut s = self.ai_load_settings().for_write(Settings::default())?;
                if let Some(w) = action.get("where") {
                    s.where_ = serde_json::from_value::<Where>(w.clone()).map_err(|_| "where AI runs")?;
                }
                if let Some(svc) = action["service"].as_str() {
                    if !commonty_ai::route::SERVICES.contains(&svc) {
                        return Err("not a service chat reads".into());
                    }
                    let r: ServiceRoutes = serde_json::from_value(action["routes"].clone()).map_err(|_| "the service's routes")?;
                    s.services.insert(svc.to_string(), r);
                }
                s.at = now();
                self.ai_write(SETTINGS, &serde_json::to_vec(&s).map_err(|e| e.to_string())?)?;
                Ok(json!({ "settings": s }))
            }
            Some("addKey") => {
                let pid = action["provider"].as_str().ok_or("which provider")?;
                let p = provider::provider(pid).ok_or("not a provider Commonty knows")?;
                let secret = action["secret"].as_str().map(str::trim).unwrap_or_default().to_string();
                if secret.len() > 512 || secret.chars().any(|c| c.is_control() || c.is_whitespace()) {
                    return Err("that is not a key".into());
                }
                if secret.is_empty() && !p.base.is_empty() {
                    return Err("paste the key".into());
                }
                let base = if p.base.is_empty() { Some(provider::base_ok(action["base"].as_str().unwrap_or(""))?.0) } else { None };
                let name = action["name"].as_str().map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty()).unwrap_or_else(|| p.name.to_string());
                let key = Key { id: chat::new_id(), provider: pid.into(), name, secret, base, removed: None, added: now() };
                // checked once with the provider's model list
                let req = provider::models_request(&key)?;
                let (status, mut body) = Https.send(&req)?;
                let mut text = Vec::new();
                let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut body, 4 << 20), &mut text);
                if status != 200 {
                    return Err(match status {
                        401 | 403 => "The provider refused the key".to_string(),
                        _ => format!("The provider answered {status}"),
                    });
                }
                let models = provider::parse_models(&text);
                // read again just before writing: unreadable stops here, nothing is written over it
                let mut keys = self.ai_load_keys().for_write(Vec::new())?;
                keys.push(key.clone());
                self.ai_write(KEYS, &serde_json::to_vec(&keys).map_err(|e| e.to_string())?)?;
                Ok(json!({ "key": key.view(), "models": models }))
            }
            Some("removeKey") => {
                let id = action["id"].as_str().ok_or("which key")?;
                // a removal is kept as a mark, so another device's older copy cannot bring the key back
                let mut keys = self.ai_load_keys().for_write(Vec::new())?;
                for k in keys.iter_mut().filter(|k| k.id == id) {
                    k.removed = Some(now());
                    k.secret.clear();
                }
                self.ai_write(KEYS, &serde_json::to_vec(&keys).map_err(|e| e.to_string())?)?;
                Ok(json!({ "ok": true }))
            }
            Some("models") => {
                let id = action["key"].as_str().ok_or("which key")?;
                let key = self.ai_keys().into_iter().find(|k| k.id == id).ok_or("no such key")?;
                let (status, mut body) = Https.send(&provider::models_request(&key)?)?;
                let mut text = Vec::new();
                let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut body, 4 << 20), &mut text);
                if status != 200 {
                    return Err(format!("The provider answered {status}"));
                }
                Ok(json!({ "models": provider::parse_models(&text) }))
            }
            Some("chats") => Ok(json!({ "chats": self.ai_chats() })),
            Some("open") => {
                let id = action["chat"].as_str().ok_or("which chat")?;
                let ch = self.ai_chat(id)?;
                Ok(json!({ "meta": self.ai_meta(id), "records": ch.records.values().collect::<Vec<_>>(), "leaf": ch.latest_leaf().map(|r| r.id.clone()) }))
            }
            Some("send") => self.ai_send(app, action),
            Some("stop") => {
                let id = action["id"].as_str().ok_or("which answer")?;
                app.state::<Ai>().stopping.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string());
                Ok(json!({ "ok": true }))
            }
            Some("rename") | Some("pin") => {
                let id = action["chat"].as_str().ok_or("which chat")?;
                let mut m = self.ai_load_meta(id).for_write(Meta::default())?;
                if let Some(t) = action["title"].as_str() {
                    m.title = t.trim().chars().take(120).collect();
                }
                if action.get("pin").is_some() {
                    m.pin = serde_json::from_value(action["pin"].clone()).map_err(|_| "the pin")?;
                }
                m.at = now();
                self.ai_write(&chat::meta_path(id).ok_or("not a chat")?, &serde_json::to_vec(&m).map_err(|e| e.to_string())?)?;
                Ok(json!({ "meta": m }))
            }
            // deleted with no history, so it is gone from the boxes too
            Some("delete") => {
                let id = action["chat"].as_str().ok_or("which chat")?;
                let folder = chat::chat_folder(id).ok_or("not a chat")?;
                self.with_client_lent(|c| {
                    let paths: Vec<String> = c.list().into_iter().filter(|l| l.path.starts_with(&folder)).map(|l| l.path).collect();
                    for p in &paths {
                        let _ = c.purge(p, p);
                    }
                    c.save().map_err(|e| e.to_string())
                })?;
                Ok(json!({ "ok": true }))
            }
            Some("addApp") => {
                let name: String = action["name"].as_str().map(str::trim).unwrap_or("").chars().take(60).collect();
                if name.is_empty() {
                    return Err("name the app".into());
                }
                let limit: Limit = serde_json::from_value(action["limit"].clone()).unwrap_or_default();
                if limit.provider.as_ref().is_some_and(|p| !self.ai_keys().iter().any(|k| &k.id == p)) {
                    return Err("no such provider key".into());
                }
                let secret = openai::new_key();
                let k = AppKey { id: chat::new_id(), name, hash: openai::key_hash(&secret), limit, daily_cap: action["dailyCap"].as_u64(), made: now(), revoked: None, last_used: None, last_program: None };
                let mut all = self.ai_load_apps().for_write(Vec::new())?;
                all.push(k.clone());
                self.ai_keep_apps(&all)?;
                // shown once, never kept
                Ok(json!({ "app": app_view(&k), "key": secret }))
            }
            Some("revokeApp") => {
                let id = action["id"].as_str().ok_or("which app")?;
                let mut all = self.ai_load_apps().for_write(Vec::new())?;
                for k in all.iter_mut().filter(|k| k.id == id) {
                    k.revoked = Some(now());
                }
                self.ai_keep_apps(&all)?;
                Ok(json!({ "ok": true }))
            }
            Some("endpoint") => crate::ai_endpoint::set(app, action["on"].as_bool().unwrap_or(false)),
            // hearing and speaking on the device come with Dictation's runtime
            // asks of programs' agent sessions, answered here and nowhere else (docs/design/ai.md, Agent)
            Some("asks") => Ok(json!({ "asks": app.state::<Ai>().sessions.waiting().into_iter().map(|(session, ask, summary)| json!({ "session": session, "ask": ask, "summary": summary })).collect::<Vec<_>>() })),
            Some("answerAsk") => {
                let (session, ask) = (action["session"].as_str().ok_or("which session")?, action["ask"].as_str().ok_or("which ask")?);
                let answer = match action["allow"].as_bool() {
                    Some(true) => commonty_ai_agent::Answer::Yes,
                    Some(false) => commonty_ai_agent::Answer::No,
                    None => commonty_ai_agent::Answer::Later,
                };
                app.state::<Ai>().sessions.answer(session, ask, answer).map_err(|e| format!("{e:?}"))?;
                Ok(json!({ "ok": true }))
            }
            Some("voice") => Err("Voice comes with Dictation on this device".into()),
            _ => Err("not an AI action".into()),
        }
    }

    /// A message sent: kept at once, answered behind, streamed to the window
    fn ai_agent(&self, app: &AppHandle, req: commonty_agent::proto::Request) -> Result<commonty_agent::server::Reply, String> {
        use commonty_agent::server::Reply;
        use commonty_ai::dispatch::{self, Host};
        use commonty_ai::runtime::backend::{Message, Tool};
        use commonty_ai::sdk::Request as Sdk;
        struct Provider<'a>(&'a Device, &'a AppHandle);
        impl Host for Provider<'_> {
            fn run(&mut self, r: &Sdk) -> Result<Value, String> {
                let keys = self.0.ai_keys();
                let ai = self.1.state::<Ai>();
                match r {
                    Sdk::SessionStart { where_, folder, route, mode, .. } => {
                        use commonty_ai::rules::Mode;
                        if *where_ != commonty_ai::sdk::Where::Local {
                            return Err("cloud sessions are not available yet".into());
                        }
                        if *mode == Mode::Full {
                            return Err("that mode is for cloud sessions".into());
                        }
                        let folder = commonty_ai_agent::folder::Folder::new(std::path::Path::new(folder.as_deref().ok_or("a session names its folder")?)).map_err(|_| "that folder is not there")?;
                        let (key, model) = route.as_deref().and_then(|r| r.split_once(':')).filter(|(k, m)| !k.is_empty() && !m.is_empty() && keys.iter().any(|x| x.id == *k)).map(|(k, m)| (k.to_string(), m.to_string())).ok_or("name a model as route \"<key id>:<model>\"")?;
                        let root = folder.root().to_path_buf();
                        let tools = commonty_ai_agent::toolbox::Toolbox::default()
                            .with(Box::new(commonty_ai_agent::filetools::FileTools { folder }))
                            .with(Box::new(commonty_ai_agent::nettool::NetTools { fetch: SessionFetch }))
                            .with(run_tools(root));
                        let made = commonty_ai_agent::host::Made { model: Box::new(ProviderModel { app: self.1.clone(), key, model }), tools: Box::new(tools), member: commonty_ai::rules::Rules::default(), program: None, mode: *mode, max_turns: 20 };
                        let id = ai.sessions.start(made, now(), |f| self.0.behind("ai", move |_| f())).map_err(|e| format!("{e:?}"))?;
                        // said at the start, plainly, where no command can run
                        Ok(json!({ "session": id, "runsCommands": commonty_ai_agent::runtool::no_commands_here().is_none(), "note": commonty_ai_agent::runtool::no_commands_here() }))
                    }
                    Sdk::SessionSend { session, message } => {
                        ai.sessions.send(session, message).map_err(|e| format!("{e:?}"))?;
                        Ok(json!({ "ok": true }))
                    }
                    Sdk::SessionEvents { session, from } => {
                        // a client that says where it is reads from there and leaves the shared place alone
                        let own = from.is_some();
                        let from = from.unwrap_or_else(|| ai.cursors.lock().unwrap_or_else(|e| e.into_inner()).get(session).copied().unwrap_or(0));
                        let events = ai.sessions.events(session, from, 1000).map_err(|e| format!("{e:?}"))?;
                        if !own {
                            ai.cursors.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), from + events.len());
                        }
                        Ok(json!({ "events": events, "next": from + events.len() }))
                    }
                    Sdk::SessionStop { session } => {
                        ai.sessions.stop(session).map_err(|e| format!("{e:?}"))?;
                        ai.cursors.lock().unwrap_or_else(|e| e.into_inner()).remove(session);
                        Ok(json!({ "ok": true }))
                    }
                    // what this device can offer today: the member's provider keys, by name
                    Sdk::Models { .. } => Ok(json!({ "models": keys.iter().map(|k| json!({ "route": format!("{}:", k.id), "provider": k.provider, "name": k.name })).collect::<Vec<_>>(), "note": "Models on devices and boxes are not available yet" })),
                    // judged and found allowed: the chat itself runs on a thread of its own, streaming
                    Sdk::Chat { messages, route, tools, .. } => Ok(json!({ "chat": { "messages": messages, "route": route, "tools": tools } })),
                    _ => Err("this call is not available yet".into()),
                }
            }
        }
        let bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
        let mut host = Provider(self, app);
        // the program has been allowed the AI service (the agent's own gate); sessions it starts, writes to and stops are its own,
        // and what a session's tools may do is judged by the session's own rules and mode
        let member = commonty_ai::rules::Rules::parse(r#"{"allow":["ai.sessionstart","ai.sessionsend","ai.sessionstop"]}"#).map(|(r, _)| r).unwrap_or_default();
        let done = match dispatch::handle(&mut host, &member, None, &bytes) {
            dispatch::Reply::Done(v) => v,
            dispatch::Reply::Ask { name } => return Err(format!("{name} asks the member, in the app's own window; that is not available yet")),
            dispatch::Reply::Refused(why) => return Err(why),
        };
        let Some(chat) = done.get("chat") else { return Ok(Reply::Json(done)) };
        let messages: Vec<Message> = serde_json::from_value(chat["messages"].clone()).map_err(|e| e.to_string())?;
        let tools: Vec<Tool> = serde_json::from_value(chat["tools"].clone()).map_err(|e| e.to_string())?;
        // a provider key and its model, named by the program as "<key id>:<model>": no routing without models
        let keys = self.ai_keys();
        let (key, model) = chat["route"]
            .as_str()
            .and_then(|r| r.split_once(':'))
            .filter(|(k, m)| !k.is_empty() && !m.is_empty() && keys.iter().any(|x| x.id == *k))
            .map(|(k, m)| (k.to_string(), m.to_string()))
            .ok_or("name a model as route \"<key id>:<model>\"; models on devices and boxes are not available yet")?;
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        // for this sitting, on a thread of its own: not begun while locked
        let started = self.behind("ai", move |s| {
            let d = s.device();
            let keys = d.ai_keys();
            let settings = d.ai_settings();
            let limit = Limit { provider: Some(key), ..Default::default() };
            let cands = candidates(&keys, &model);
            let runner = AppRunner { keys: &keys, http: &Https };
            let ask = Ask { settings: &settings, limit: &limit, candidates: &cands, max_wait: 60.0, messages, passages: vec![], tools, limits: Limits::default() };
            let line = |v: Value| -> Vec<u8> { format!("{v}\n").into_bytes() };
            let result = engine::answer(ask, &runner, &mut |e| {
                let piece = match &e {
                    Event::Text { text } => Some(line(json!({ "type": "text", "text": text }))),
                    Event::ToolCall { call } => Some(line(json!({ "type": "tool_call", "call": call }))),
                    _ => None,
                };
                // the program went away: stop asking the model
                match piece {
                    Some(p) => {
                        if tx.send(p).is_err() { Flow::Stop } else { Flow::Go }
                    }
                    None => Flow::Go,
                }
            });
            let _ = match result {
                Ok(a) => tx.send(line(json!({ "type": "provenance", "provenance": a.provenance }))),
                Err(e) => tx.send(line(json!({ "type": "error", "error": e.to_string() }))),
            };
            let _ = tx.send(line(json!({ "type": "done" })));
        });
        if !started {
            return Err("Commonty is locked".into());
        }
        Ok(Reply::Then(json!({ "ok": true, "stream": "events" }), vec![Box::new(Lines { rx, held: vec![], at: 0 })]))
    }

    fn ai_send(&self, app: &AppHandle, action: &Value) -> Result<Value, String> {
        let text = action["text"].as_str().unwrap_or("");
        if text.len() > MOST_TEXT {
            return Err("the message is too long".into());
        }
        let mut parts = vec![];
        if !text.trim().is_empty() {
            parts.push(Part::Text { text: text.to_string() });
        }
        for img in action["images"].as_array().into_iter().flatten().take(MOST_IMAGES + 1) {
            if parts.len() > MOST_IMAGES {
                return Err(format!("at most {MOST_IMAGES} pictures"));
            }
            let mime = img["mime"].as_str().filter(|m| ["image/png", "image/jpeg", "image/webp", "image/gif"].contains(m)).ok_or("pictures are PNG, JPEG, WebP or GIF")?;
            let data = img["data"].as_str().filter(|d| d.len() <= MOST_IMAGE * 4 / 3 + 4).ok_or("a picture too large")?;
            parts.push(Part::Image { mime: mime.into(), data: data.into() });
        }
        let chat_id = match action["chat"].as_str() {
            Some(c) if chat::id_ok(c) => c.to_string(),
            Some(_) => return Err("not a chat".into()),
            None => chat::new_id(),
        };
        let parent = str_of(action, "parent").filter(|p| chat::id_ok(p));
        let regenerate = action["regenerate"].as_bool().unwrap_or(false);
        let mut ch = self.ai_chat(&chat_id)?;
        let mut meta = self.ai_load_meta(&chat_id).for_write(Meta::default())?;
        if let Some(pin) = action.get("pin").filter(|p| !p.is_null()) {
            meta.pin = serde_json::from_value(pin.clone()).map_err(|_| "the pin")?;
        }
        let keys = self.ai_keys();
        let key = meta.pin.provider.clone().or_else(|| keys.first().map(|k| k.id.clone())).ok_or("Add a provider key in Settings, AI to start")?;
        let model = meta.pin.model.clone().filter(|m| !m.is_empty()).ok_or("Pick a model for this chat")?;
        meta.pin.provider = Some(key);
        // the question kept first (unless the last answer is asked again)
        let question_id = if regenerate {
            parent.clone().ok_or("which question")?
        } else {
            if parts.is_empty() {
                return Err("an empty message".into());
            }
            let q = Record { id: chat::new_id(), parent: parent.clone(), role: Role::User, parts, tool_calls: vec![], tool_call_id: None, provenance: None, error: None, at: now() };
            self.ai_write(&chat::record_path(&chat_id, &q.id).ok_or("not a chat")?, &q.bytes())?;
            ch.add(q.clone());
            q.id
        };
        if meta.title.is_empty() {
            meta.title = ch.title();
        }
        meta.at = now();
        self.ai_write(&chat::meta_path(&chat_id).ok_or("not a chat")?, &serde_json::to_vec(&meta).map_err(|e| e.to_string())?)?;
        let answer_id = chat::new_id();
        let messages: Vec<Message> = ch.messages(&question_id);
        let settings = self.ai_settings();
        let (app2, chat2, aid, qid, pin) = (app.clone(), chat_id.clone(), answer_id.clone(), question_id.clone(), meta.pin.clone());
        // for this sitting, on a thread of its own (the device's `behind`): not begun while locked
        let started = self.behind("ai", move |s| {
            let device = s.device();
            let mut said = String::new();
            let cands = candidates(&keys, &model);
            let runner = AppRunner { keys: &keys, http: &Https };
            let ask = Ask { settings: &settings, limit: &pin, candidates: &cands, max_wait: 30.0, messages, passages: vec![], tools: vec![], limits: Limits { max_output: 16_000, ..Default::default() } };
            let result = engine::answer(ask, &runner, &mut |e| {
                if let Event::Text { text } = &e {
                    said.push_str(text);
                    tell(&app2, &json!({ "chat": chat2, "id": aid, "text": text }));
                }
                let stop = app2.state::<Ai>().stopping.lock().unwrap_or_else(|e| e.into_inner()).remove(&aid);
                if stop { Flow::Stop } else { Flow::Go }
            });
            let (provenance, error) = match result {
                Ok(a) => (Some(a.provenance), None),
                Err(e) => (None, Some(e.to_string())),
            };
            let r = Record { id: aid.clone(), parent: Some(qid), role: Role::Assistant, parts: if said.is_empty() { vec![] } else { vec![Part::Text { text: said }] }, tool_calls: vec![], tool_call_id: None, provenance, error, at: now() };
            let kept = chat::record_path(&chat2, &aid).ok_or_else(|| "not a chat".to_string()).and_then(|p| device.ai_write(&p, &r.bytes()));
            tell(&app2, &json!({ "chat": chat2, "id": aid, "done": r, "kept": kept.err() }));
        });
        if !started {
            return Err("Commonty is locked".into());
        }
        Ok(json!({ "chat": chat_id, "question": question_id, "answer": answer_id, "meta": meta }))
    }
}

/// A session's model: a provider key's model, asked a turn at a time
struct ProviderModel {
    app: AppHandle,
    key: String,
    model: String,
}

impl commonty_ai_agent::Model for ProviderModel {
    fn turn(&mut self, messages: &[commonty_ai::runtime::backend::Message], tools: &[commonty_ai::runtime::backend::Tool]) -> Result<commonty_ai_agent::Turn, String> {
        let d = self.app.state::<Device>();
        let keys = d.ai_keys();
        let settings = d.ai_settings();
        let limit = Limit { provider: Some(self.key.clone()), ..Default::default() };
        let cands = candidates(&keys, &self.model);
        let runner = AppRunner { keys: &keys, http: &Https };
        let ask = Ask { settings: &settings, limit: &limit, candidates: &cands, max_wait: 60.0, messages: messages.to_vec(), passages: vec![], tools: tools.to_vec(), limits: Limits::default() };
        let (mut text, mut calls) = (String::new(), vec![]);
        engine::answer(ask, &runner, &mut |e| {
            match e {
                Event::Text { text: t } => text.push_str(&t),
                Event::ToolCall { call } => calls.push(call),
                _ => {}
            }
            Flow::Go
        })
        .map_err(|e| e.to_string())?;
        Ok(commonty_ai_agent::Turn { text, calls })
    }
}

/// Lines the chat thread sends, read as bytes as they come: the stream the program reads
struct Lines {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    held: Vec<u8>,
    at: usize,
}

impl std::io::Read for Lines {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.held.len() {
            match self.rx.recv() {
                Ok(b) => {
                    self.held = b;
                    self.at = 0;
                }
                // the thread is done: the stream ends
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.held.len() - self.at);
        out[..n].copy_from_slice(&self.held[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

fn app_view(k: &AppKey) -> Value {
    json!({ "id": k.id, "name": k.name, "limit": k.limit, "dailyCap": k.daily_cap, "made": k.made, "lastUsed": k.last_used, "lastProgram": k.last_program })
}

/// The Run tool of a local session: Linux's sandbox, or on a system that has none a tool that
/// refuses every command and says so
#[cfg(target_os = "linux")]
fn run_tools(root: std::path::PathBuf) -> Box<dyn commonty_ai_agent::Tools + Send> {
    use commonty_ai_agent::sandbox::{Files, Network, ProcessSandbox};
    Box::new(commonty_ai_agent::runtool::RunTools { sandbox: ProcessSandbox { folder: root, seconds: 120, memory: 2 << 30, network: Network::Cut, files: Files::Confined, path: "/usr/bin:/bin".into() } })
}

#[cfg(not(target_os = "linux"))]
fn run_tools(_: std::path::PathBuf) -> Box<dyn commonty_ai_agent::Tools + Send> {
    Box::new(commonty_ai_agent::runtool::RunTools { sandbox: commonty_ai_agent::runtool::NoSandbox })
}

#[cfg(test)]
mod tests {
    /// The agent's AI requests (app/agent, the device's core, which does not know the AI app) and the
    /// AI app's own set (commonty_ai::sdk) must agree on every call, or a call parses on one side only
    #[test]
    fn the_agent_s_ai_requests_are_the_ai_apps_requests() {
        use commonty_agent::proto::{parse, Request, Service};
        let calls = [
            serde_json::json!({ "do": "ai.models" }),
            serde_json::json!({ "do": "ai.chat", "messages": [{ "role": "user", "parts": [{ "type": "text", "text": "hi" }] }], "route": "k1:m", "stream": true }),
            serde_json::json!({ "do": "ai.embed", "texts": ["a"] }),
            serde_json::json!({ "do": "ai.context.search", "query": "q", "services": ["mail"], "limit": 5 }),
            serde_json::json!({ "do": "ai.session.start", "where": "local", "folder": "/x", "mode": "ask" }),
            serde_json::json!({ "do": "ai.session.send", "session": "s1", "message": "go" }),
            serde_json::json!({ "do": "ai.session.events", "session": "s1" }),
            serde_json::json!({ "do": "ai.session.events", "session": "s1", "from": 4 }),
            serde_json::json!({ "do": "ai.session.stop", "session": "s1" }),
            serde_json::json!({ "do": "ai.provenance", "answer": "a1" }),
        ];
        for c in calls {
            let req: Request = parse(c.to_string().as_bytes()).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert_eq!(req.service(), Service::Ai);
            let again = serde_json::to_vec(&req).unwrap();
            assert!(commonty_ai::sdk::parse(&again).is_ok(), "{c}");
        }
    }
}
