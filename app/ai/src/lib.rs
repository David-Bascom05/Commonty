//! Commonty AI in the app (docs/design/ai.md): the AI screen's calls (chats,
//! where AI runs, each service's routes, provider keys, app keys), and the
//! answers themselves, told to the window as they are written.
//!
//! Everything kept is saved through core (`saves`): on this device's disk,
//! sealed, before the window hears it is done, and never waiting for a sync;
//! only a message with a picture, larger than a save may be, goes into
//! storage directly. A provider key is read only here, sent only to its
//! provider from this device, and never to the window, a box or a log.
//!
//! A lock ends every answer being written, and the engine's process with the
//! words in it. What was written by then is saved, sealed; an answer by this
//! device's own model goes on from there after the unlock.
use memory::Seen;
use commonty_app_device::device::{now, Device};
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::{NotSaved, Stamp};
use commonty_app_device::sitting::Sitting;
use commonty_storage::client::Client;
use commonty_ai::chat::{self, Chat, Meta, Record, Without};
use commonty_ai::context::NOTHING;
use commonty_ai::files::{File, HERE, MOST_FILES};
use commonty_ai::keep::{self, Loaded};
use commonty_ai::engine::{self, Ask, Ran, Runner};
use commonty_ai::openai::{self, AppKey};
use commonty_ai::project::{self, Project};
use commonty_ai::provider::{self, Http, Key, Request};
use commonty_ai::chatgpt as api;
use commonty_ai::route::{Candidate, Limit, Route, Settings};
use commonty_ai::search::{self, Source};
use commonty_ai::attest::Proof;
use commonty_ai::runtime::backend::{Done, Event, Flow, Job, Level, Limits, Message, Part, Role};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::BufRead;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub mod aloud;
pub mod by;
pub mod chatgpt;
pub mod endpoint;
pub mod boxes;
pub mod files;
mod keys;
mod local;
pub mod memory;
pub mod projects;
pub mod share;
pub mod things;
pub use local::{engine_process, ENGINE_FLAG};

const APP: &str = "ai";

pub const SETTINGS: &str = "ai/settings";
pub const KEYS: &str = "ai/keys";
pub const APPS: &str = "ai/apps";
/// pictures a message may carry, and their size
/// two scans' pages, and what a provider takes at once with one record of a chat (`chat::MOST_RECORD`)
const MOST_IMAGES: usize = 20;
const MOST_OF_IMAGES: usize = 12 * 1024 * 1024;
const MOST_IMAGE: usize = 8 * 1024 * 1024;
const MOST_TEXT: usize = 256 * 1024;

/// How the page is told of an answer's words: the window's part
pub type Tell = Box<dyn Fn(&Value) + Send + Sync>;

/// An answer being written
struct Writing {
    chat: String,
    /// the sitting it is written in
    sitting: Begun,
    record: Mutex<Record>,
    /// the save it is written on
    on: Mutex<Option<Stamp>>,
    /// stopped by the person, or by a lock
    stop: Mutex<Option<Why>>,
}

/// What something was begun in: which device's folder, and its sitting. Sittings are numbered by each device, and work
/// that outlived a lock tells of it late: it ends what was begun in its own device's sitting, or before it, only
#[derive(Default, Clone, PartialEq)]
pub(crate) struct Begun(std::path::PathBuf, u64);

impl Begun {
    pub(crate) fn now(d: &Device) -> Result<Begun, String> {
        Ok(Begun(d.dir.clone(), d.sitting().ok_or("locked")?))
    }

    pub(crate) fn over(&self, d: &Device, ended: u64) -> bool {
        self.0 == d.dir && self.1 <= ended
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Asked,
    Locked,
}

impl Writing {
    fn keep(&self, d: &Device) -> Result<(), String> {
        // one at a time, each on the one before, and the newest words last
        let mut on = held(&self.on);
        let (bytes, id) = {
            let r = held(&self.record);
            (r.bytes(), r.id.clone())
        };
        let name = chat::record_path(&self.chat, &id).ok_or("not a chat")?;
        *on = Some(d.saves(APP).save(&name, &bytes, *on).map_err(|e| e.to_string())?);
        Ok(())
    }
}

/// What AI holds outside the device's memory, all of it let go by `forget`
#[derive(Default)]
struct Ai {
    tell: OnceLock<Tell>,
    writing: Mutex<Vec<Arc<Writing>>>,
    endpoint: Mutex<Option<endpoint::Running>>,
    /// a turn, and nothing in it
    going_on: Mutex<()>,
    /// the person's turn at the address for programs, or the unlock's: neither opens it over the other's off
    switching: Mutex<()>,
    /// sign-ins that are over, ended at OpenAI one at a time
    ending: Mutex<()>,
    /// ChatGPT's tokens are replaced one at a time
    refreshing: Mutex<()>,
}

fn ai() -> &'static Ai {
    static AI: OnceLock<Ai> = OnceLock::new();
    AI.get_or_init(Ai::default)
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Those answers said to be over, and nothing added to them from here on
fn end_answers(which: impl Fn(&Writing) -> bool, why: Why) -> Vec<Arc<Writing>> {
    let mut all = held(&ai().writing);
    let (over, on) = std::mem::take(&mut *all).into_iter().partition(|w| which(w));
    *all = on;
    drop(all);
    let over: Vec<Arc<Writing>> = over;
    for w in &over {
        *held(&w.stop) = Some(why);
    }
    over
}

/// Asked to stop by the person: each ends itself, with what it has
fn stop_answers(which: impl Fn(&Writing) -> bool) {
    for w in held(&ai().writing).iter().filter(|w| which(w)) {
        *held(&w.stop) = Some(Why::Asked);
    }
}

struct Told;
impl Service for Told {
    // Asked again after work of a sitting that was over by then: what a newer
    // sitting has begun is not its to end
    fn forget(&self, device: &Device, ended: u64) {
        held(&ai().endpoint).take_if(|r| r.sitting.over(device, ended));
        for w in end_answers(|w| w.sitting.over(device, ended), Why::Locked) {
            // a save while locked is sealed to the account's own key
            if let Err(e) = w.keep(device) {
                eprintln!("AI: an answer cut by the lock was not kept whole: {e}");
            }
        }
        // the person's words are in that process too
        local::end(device, ended);
    }

    // as the sitting begins, not after its sync (`after_unlock`), which a slow
    // network keeps for long and which may give way
    fn keep_keys(&self, sitting: &Sitting, _: &Client) {
        sitting.device().behind(APP, |s| go_on(s.device()));
        // beside it: with no network this takes a while
        sitting.device().behind(APP, |s| chatgpt::end_over(s.device()));
    }

    // what another device wrote into a chat deleted here goes too; behind, so a sync waits for none of it
    fn after_sync(&self, device: &Device) {
        device.behind(APP, |s| clear(s.device()));
        // it asks OpenAI, and nothing waits for that
        device.behind(APP, |s| chatgpt::end_over(s.device()));
    }

    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains(APP) {
            device.tell_page(APP);
        }
    }
}

/// How the page hears of answers, set once by the shell when it has a window
pub fn tell_through(tell: Tell) {
    let _ = ai().tell.set(tell);
}

/// Called by app/tauri/src/services.rs before the window starts
pub fn register() {
    hooks::register(APP, &Told);
}

/// The HTTPS client providers are reached with: no redirect is followed,
/// so a key never goes to another host; HTTP only to this computer or the
/// home network, and only for a base the member typed
pub struct Https;

/// The most a provider may take to list its models
const LISTED: Duration = Duration::from_secs(20);

/// A chat's, with when its request left and when the answer began, since Send was pressed
struct Timed {
    pressed: Instant,
    asked: OnceLock<Duration>,
    /// the last answer, and how many there were: a refused thinking level is asked again
    answered: Mutex<(Option<(Duration, u16)>, u32)>,
}

impl Http for Timed {
    fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
        let _ = self.asked.set(self.pressed.elapsed());
        let got = Https.send(r)?;
        let mut a = held(&self.answered);
        *a = (Some((self.pressed.elapsed(), got.0)), a.1 + 1);
        Ok(got)
    }
}

impl Timed {
    /// Where the time of an answer went, ours or the provider's: a line of `ai.log`, with no word of the chat
    fn log(&self, d: &Device, pin: &Limit, keys: &[Key], level: Level, rest: [(&str, Option<Duration>); 3]) {
        let (Some(asked), Some(id)) = (self.asked.get(), &pin.provider) else { return };
        let who = keys.iter().find(|k| k.id == *id).map_or(id.as_str(), |k| &k.provider);
        let mut line = format!("{who} {} {level:?}: sent after {} ms", pin.model.as_deref().unwrap_or(""), asked.as_millis());
        if let (Some((at, status)), n) = *held(&self.answered) {
            line += &format!(", answered {status} at {} ms{}", at.as_millis(), if n > 1 { format!(" (asked {n} times)") } else { String::new() });
        }
        for (what, at) in rest {
            if let Some(at) = at {
                line += &format!(", {what} at {} ms", at.as_millis());
            }
        }
        d.log_line("ai.log", &line);
    }
}

/// The same, for a question whose answer is a word: over in ten seconds
pub(crate) struct Brief;

impl Http for Https {
    fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
        // a list of models, whole; an answer may begin late and take long
        sent(r, (r.method == "GET").then_some(LISTED))
    }
}

impl Http for Brief {
    fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
        sent(r, Some(Duration::from_secs(10)))
    }
}

fn sent(r: &Request, whole: Option<Duration>) -> Result<(u16, Box<dyn BufRead + Send>), String> {
    {
        let (_, plain_ok) = provider::base_ok(&r.url)?;
        let config = ureq::Agent::config_builder();
        // a proxy would read the key: over plain HTTP it goes to the server itself or nowhere
        let config = if plain_ok { config.proxy(None) } else { config };
        let agent: ureq::Agent = config
            .https_only(!plain_ok)
            .timeout_global(whole)
            .timeout_recv_response(Some(Duration::from_secs(300)))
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

/// Runs a job where the router chose: a provider with the member's key,
/// this device's own model, or the member's own box
pub struct AppRunner<'a> {
    pub device: &'a Device,
    /// a chat's next message is read on from the last; a program's request
    /// leaves nothing behind in the model's memory
    pub remember: bool,
    pub keys: &'a [Key],
    pub http: &'a dyn Http,
}

impl Runner for AppRunner<'_> {
    fn run(&self, on: &Candidate, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
        match on.route {
            Route::Provider if on.name == api::ID => {
                let (done, id) = chatgpt::run(self.device, self.http, &on.model, job, out)?;
                Ok((done, Ran { provider_model: Some(on.model.clone()), request_id: id, name: Some(api::NAME.into()), ..Default::default() }))
            }
            Route::Provider => {
                let key = self.keys.iter().find(|k| k.id == on.name).ok_or("that key was removed")?;
                let (done, id) = provider::run(self.http, key, &on.model, job, out)?;
                let name = provider::provider(&key.provider).map_or("Provider", |p| p.name);
                Ok((done, Ran { provider_model: Some(on.model.clone()), request_id: id, name: Some(name.to_string()), ..Default::default() }))
            }
            Route::Device => local::run(self.device, &on.model, job, self.remember, out),
            Route::Own => boxes::run(self.device, on, job, self.remember, out),
            _ => Err("this route is not reachable from this device yet".into()),
        }
    }
}

/// The model already on this device that may answer another part of the app
/// (Monty), where AI is on and may run here. Nothing is downloaded for it
pub fn on_this_device(d: &Device) -> Option<String> {
    let set = d.ai_settings();
    (set.on && set.where_.allows(Route::Device)).then(|| local::candidates(d).into_iter().next().map(|c| c.model))?
}

/// `job` asked of the `on_this_device` model
pub fn run_on_this_device(d: &Device, model: &str, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, String> {
    local::run(d, model, job, false, out).map(|(done, _)| done)
}

/// The candidates this device can offer: its own model, the member's boxes, and each provider key for the model asked
pub fn candidates(d: &Device, keys: &[Key], model: Option<&str>) -> Vec<Candidate> {
    let mut all = local::candidates(d);
    all.extend(boxes::candidates(d));
    if let Some(model) = model {
        all.extend(keys.iter().map(|k| at_provider(&k.id, model)));
    }
    all
}

fn at_provider(name: &str, model: &str) -> Candidate {
    Candidate { route: Route::Provider, name: name.into(), model: model.into(), rank: 100, good: true, wait: 1.0, speed: 50.0, proof: Proof::Own }
}

/// Nothing chosen: this device's own model where it has one, as the page
/// says, so a chat never goes to a box because one became ready. A model asked
/// for by its name is answered where it is
fn here_first(limit: &mut Limit, all: &[Candidate]) {
    if limit.routes.is_none() && limit.provider.is_none() && all.iter().any(|c| c.route == Route::Device && limit.model.as_ref().is_none_or(|m| *m == c.model)) {
        limit.routes = Some(vec![Route::Device]);
    }
}

fn tell(detail: &Value) {
    if let Some(t) = ai().tell.get() {
        t(detail);
    }
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().map(String::from)
}

/// The copies of one name, the newest first (two devices that changed it
/// before syncing leave more than one), and the save to write on
fn copies(d: &Device, name: &str) -> Result<(Vec<Vec<u8>>, Option<Stamp>), String> {
    let Some(t) = d.saves(APP).read(name)? else { return Ok((vec![], None)) };
    let mut all = vec![t.bytes];
    for o in &t.others {
        all.push(d.saves(APP).read_other(name, o.stamp)?);
    }
    Ok((all, Some(t.stamp)))
}

/// Read, parsed and merged. A name that is nowhere is missing; one that is
/// there and cannot be read is unreadable, never empty.
fn load_path<T>(d: &Device, name: &str, parse: impl Fn(&[u8]) -> Option<T>, merge: impl Fn(T, T) -> T) -> Loaded<T> {
    match copies(d, name) {
        Ok((all, _)) => keep::load(&all, parse, merge),
        Err(_) => Loaded::Unreadable,
    }
}

/// `name` read, changed and written on the very version that was read; changed by another
/// meanwhile, it is read and changed again. Unreadable stops here: nothing is written over it
fn change<T: Default>(
    d: &Device, name: &str, parse: impl Fn(&[u8]) -> Option<T>, merge: impl Fn(T, T) -> T, write: impl Fn(&T) -> serde_json::Result<Vec<u8>>, mut to: impl FnMut(&mut T),
) -> Result<(), String> {
    commonty_app_core::apps::declared(APP, name)?;
    loop {
        let (loaded, on) = match copies(d, name) {
            Ok((all, on)) => (keep::load(&all, &parse, &merge), on),
            Err(_) => (Loaded::Unreadable, None),
        };
        let mut v = loaded.for_write(T::default())?;
        to(&mut v);
        match d.saves(APP).save(name, &write(&v).map_err(|e| e.to_string())?, on) {
            Ok(_) => return Ok(()),
            Err(NotSaved::Changed) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn change_keys(d: &Device, to: impl FnMut(&mut Vec<Key>)) -> Result<(), String> {
    change(d, KEYS, |b| serde_json::from_slice(b).ok(), keep::merge_provider_keys, serde_json::to_vec, to)
}

/// Every name under `prefix`, sent to the boxes or not, without the chats deleted
fn names(d: &Device, prefix: &str) -> Result<std::collections::BTreeSet<String>, String> {
    let mut all: std::collections::BTreeSet<String> = d.with_client(|c| Ok(c.list().into_iter().map(|l| l.path).filter(|n| n.starts_with(prefix)).collect()))?;
    for w in d.saves(APP).waiting() {
        all.extend(Some(w.name.ok_or("something of AI's saved here cannot be read")?).filter(|n| n.starts_with(prefix)));
    }
    Ok(all)
}

/// Chats, projects and their files deleted, on any device. The mark is only the id and stays: another device's
/// answer or draft may come at any later time
fn gone(d: &Device) -> Result<HashSet<String>, String> {
    Ok(names(d, chat::GONE)?.into_iter().filter_map(|n| n.strip_prefix(chat::GONE).map(String::from)).collect())
}

/// Deleted, on every device: the mark now, its files behind the window (`clear`)
fn purge_mark(d: &Device, id: &str) -> Result<(), String> {
    d.ai_write(&format!("{}{id}", chat::GONE), b"{}")?;
    d.behind(APP, |s| clear(s.device()));
    Ok(())
}

/// Refuses a deleted chat: what is written into one would be taken away again
fn still_there(d: &Device, id: &str) -> Result<(), String> {
    if gone(d)?.contains(id) { Err("this chat was deleted".into()) } else { Ok(()) }
}

/// The deleted chats' files, and what opened the keys removed, taken from storage with their
/// history, behind the window: as a chat is deleted, after an unlock and after a sync
fn clear(d: &Device) {
    // one at a time: a deletion, an unlock and a sync may ask at once
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    if let Err(e) = keys::clear(d) {
        eprintln!("AI: a removed key is not cleared yet: {e}");
    }
    chatgpt::clear(d);
    if let Err(e) = clear_chats(d) {
        // asked again after the next sync
        eprintln!("AI: a deleted chat is not cleared yet: {e}");
    }
}

fn clear_chats(d: &Device) -> Result<(), String> {
    let gone = gone(d)?;
    if gone.is_empty() {
        return Ok(());
    }
    let mut left: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for n in names(d, "ai/")? {
        let id = n.strip_prefix(DRAFTS).or_else(|| n.strip_prefix(chat::FOLDER)?.split('/').next()).unwrap_or_default().to_string();
        if gone.contains(&id) {
            left.entry(id).or_default().push(n);
        } else if let Some(id) = n.strip_prefix(commonty_ai::memory::FOLDER).filter(|id| gone.contains(*id)) {
            left.entry(id.into()).or_default().push(n);
        } else if let Some(id) = n.strip_prefix(project::FOLDER).and_then(|p| p.split('/').find(|id| gone.contains(*id))) {
            left.entry(id.into()).or_default().push(n);
        }
    }
    // a draft let go is in no list, and its older versions are still there
    for id in &gone {
        let Some(draft) = draft_name(id) else { continue };
        if d.with_client(|c| Ok(c.history(&draft).is_ok_and(|h| !h.is_empty())))? {
            let all = left.entry(id.clone()).or_default();
            if !all.contains(&draft) {
                all.push(draft);
            }
        }
    }
    for (id, all) in left {
        // an answer in it is still ending, and clears it when it has
        if held(&ai().writing).iter().any(|w| w.chat == id) {
            continue;
        }
        purge(d, &all)?;
    }
    Ok(())
}

/// Files taken from storage with every version of them, and from what waits here for the boxes.
/// Storage is held from the first to the last, so no upload comes between and brings one back.
/// What waits goes last: cut short before that, its name is still found and it is all done again
fn purge(d: &Device, all: &[String]) -> Result<(), String> {
    let folder = commonty_app_device::saves::folder(&d.storage_dir());
    d.by(APP).with_client_mut_bg(|c| {
        for n in all {
            match c.purge(n, n) {
                Ok(_) | Err(commonty_storage::Error::NotFound(_)) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        c.save().map_err(|e| e.to_string())?;
        // whichever text of it waits, the newest or one older than another device's
        for n in folder.waiting(Some(c.ring())).into_iter().filter(|w| w.app == APP).filter_map(|w| w.name).filter(|n| all.contains(n)) {
            folder.remove_waiting(APP, &n).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

fn let_go(d: &Device, name: &str) -> Result<(), String> {
    match d.saves(APP).read(name)? {
        Some(t) => d.saves(APP).remove(name, t.stamp).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// This device, in the names of what is its own among the account's
fn this_device(d: &Device) -> Result<String, String> {
    let me = d.with_client(|c| c.devices().into_iter().find(|x| x.3).map(|x| x.0).ok_or("this device is not in its storage".into()))?;
    Ok(format!("{me:016x}"))
}

/// The answers this device was writing when it was locked or closed
fn list_of_writing(d: &Device) -> Result<String, String> {
    Ok(format!("ai/writing/{}", this_device(d)?))
}

/// That list as `ai().writing` is now. A lock leaves it as it is
fn note_writing(d: &Device) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    let Some(sitting) = d.this_sitting() else { return };
    let all: Vec<Value> = held(&ai().writing).iter().map(|w| json!([w.chat, held(&w.record).id])).collect();
    let kept = list_of_writing(d).and_then(|n| {
        let on = d.saves(APP).read(&n)?.map(|t| t.stamp);
        if !sitting.now() {
            return Ok(());
        }
        d.saves(APP).save(&n, json!(all).to_string().as_bytes(), on).map(drop).map_err(|e| e.to_string())
    });
    if let Err(e) = kept {
        eprintln!("AI: {e}");
    }
}

/// After an unlock: what the lock cut goes on, and what was deleted goes. It may be asked for more than once a sitting
fn go_on(d: &Device) {
    let _one = held(&ai().going_on);
    clear(d);
    if !d.ai_settings().on {
        return;
    }
    endpoint::go_on(d);
    let cut: Vec<(String, String)> = list_of_writing(d).and_then(|n| copies(d, &n)).ok().and_then(|(all, _)| serde_json::from_slice(all.first()?).ok()).unwrap_or_default();
    for (chat_id, id) in cut {
        // asked before its record is read: one that ends meanwhile is saved first, and then not in the list
        if held(&ai().writing).iter().any(|w| held(&w.record).id == id) {
            continue;
        }
        let Ok(ch) = d.ai_chat(&chat_id) else { continue };
        let Some(r) = ch.records.get(&id).filter(|r| r.unfinished).cloned() else { continue };
        let meta = d.ai_meta(&chat_id);
        if let Err(e) = inside(d, &meta).and_then(|p| write(d, &chat_id, &ch, &meta, &p, r, Instant::now())) {
            eprintln!("AI: an answer did not go on: {e}");
        }
    }
    local::go_on(d);
}

/// What the AI app adds to the device (the device is another crate now)
trait AiDevice {
    fn ai_write(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    fn ai_load_settings(&self) -> Loaded<Settings>;
    fn ai_load_keys(&self) -> Loaded<Vec<Key>>;
    fn ai_load_apps(&self) -> Loaded<Vec<AppKey>>;
    fn ai_load_meta(&self, id: &str) -> Loaded<Meta>;
    fn ai_settings(&self) -> Settings;
    fn ai_keys(&self) -> Vec<Key>;
    fn ai_apps(&self) -> Vec<AppKey>;
    fn ai_keep_apps(&self, keys: &[AppKey]) -> Result<(), String>;
    fn ai_chats(&self) -> Result<Vec<Value>, String>;
    fn ai_chat(&self, id: &str) -> Result<Chat, String>;
    fn ai_meta(&self, id: &str) -> Meta;
    fn ai(&self, action: &Value) -> Result<Value, String>;
    fn ai_read(&self, action: &Value) -> Result<Value, String>;
    fn ai_send(&self, action: &Value) -> Result<Value, String>;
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
        commonty_app_core::apps::declared(APP, path)?;
        // a message with a picture is larger than a save may be
        if bytes.len() > commonty_app_device::saves::MOST_BYTES {
            return self.by(APP).with_client_lent(|c| {
                c.put(path, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            });
        }
        let (_, on) = copies(self, path)?;
        self.saves(APP).save(path, bytes, on).map(drop).map_err(|e| e.to_string())
    }

    fn ai_settings(&self) -> Settings {
        self.ai_load_settings().for_view(Settings::default())
    }

    fn ai_keys(&self) -> Vec<Key> {
        self.ai_load_keys().for_view(Vec::new()).iter().filter(|k| k.removed.is_none()).filter_map(|k| keys::open(self, k)).collect()
    }

    fn ai_apps(&self) -> Vec<AppKey> {
        self.ai_load_apps().for_view(Vec::new())
    }

    fn ai_keep_apps(&self, keys: &[AppKey]) -> Result<(), String> {
        change(self, APPS, |b| serde_json::from_slice(b).ok(), |a: Vec<AppKey>, b: Vec<AppKey>| openai::merge_keys(&a, &b), serde_json::to_vec, |all| *all = openai::merge_keys(all, keys))
    }

    fn ai_chats(&self) -> Result<Vec<Value>, String> {
        let gone = gone(self)?;
        let mut out: Vec<(u64, Value)> = names(self, chat::FOLDER)?
            .into_iter()
            .filter_map(|n| Some(n.strip_prefix(chat::FOLDER)?.strip_suffix("/meta")?.to_string()))
            .filter(|id| chat::id_ok(id) && !gone.contains(id))
            .filter_map(|id| match self.ai_load_meta(&id) {
                Loaded::Value(m) => Some((m.at, json!({ "id": id, "title": m.title, "folder": m.folder, "at": m.at, "pin": m.pin }))),
                _ => None,
            })
            .collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.0));
        Ok(out.into_iter().map(|(_, v)| v).collect())
    }

    fn ai_chat(&self, id: &str) -> Result<Chat, String> {
        let folder = chat::chat_folder(id).ok_or("not a chat")?;
        still_there(self, id)?;
        let mut ch = Chat::default();
        for n in names(self, &folder)?.into_iter().filter(|n| !n.ends_with("/meta")) {
            // a record that cannot be read is an error, not a shorter chat: sending on a
            // partial history would answer from, and branch off, the wrong thing
            for bytes in copies(self, &n)?.0 {
                let r = Record::parse(&bytes).ok_or("a message in this chat cannot be read")?;
                // an answer's whole text over the one a lock cut
                if n.ends_with(&r.id) && ch.records.get(&r.id).is_none_or(|had| had.unfinished) {
                    ch.add(r);
                }
            }
        }
        Ok(ch)
    }

    fn ai_meta(&self, id: &str) -> Meta {
        self.ai_load_meta(id).for_view(Meta::default())
    }

    /// The window's `ai` command
    fn ai(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("state") => {
                Ok(json!({
                    "settings": self.ai_settings(),
                    "memory": memory::view(self).unwrap_or(Value::Null),
                    "monty": by::choice_view(self),
                    "keys": self.ai_keys().iter().map(Key::view).collect::<Vec<_>>(),
                    "apps": self.ai_apps().iter().filter(|k| k.revoked.is_none()).map(app_view).collect::<Vec<_>>(),
                    "providers": provider::PROVIDERS.iter().map(|p| json!({ "id": p.id, "name": p.name, "custom": p.base.is_empty(), "keysAt": p.keys_at, "levels": provider::has_levels(p), "search": search::has(p.id) })).collect::<Vec<_>>(),
                    "endpoint": { "offered": endpoint::OFFERED, "port": endpoint::port(self) },
                    "chatgpt": chatgpt::state(self),
                    "local": local::state(self),
                    "boxes": boxes::state(self),
                }))
            }
            Some("set") => {
                // checked before anything is written
                let monty = action.get("monty").map(by::chosen).transpose()?;
                let mut s = self.ai_load_settings().for_write(Settings::default())?;
                let mut programs = Ok(Value::Null);
                if let Some(on) = action["on"].as_bool() {
                    s.on = on;
                    if !on {
                        programs = endpoint::set(self, false);
                        stop_answers(|_| true);
                        local::end(self, u64::MAX);
                    }
                    s.at = now();
                }
                if let Some(chosen) = action.get("things") {
                    things::choose(&mut s, chosen)?;
                    s.at = now();
                }
                if action["on"].is_boolean() || action.get("things").is_some() {
                    self.ai_write(SETTINGS, &serde_json::to_vec(&s).map_err(|e| e.to_string())?)?;
                }
                if let Some(pin) = monty {
                    by::choose(self, pin)?;
                }
                // AI is off whatever became of that switch
                programs?;
                Ok(json!({ "settings": s, "monty": by::choice_view(self) }))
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
                let began = self.this_sitting().ok_or("locked")?;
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
                // the provider may have taken long: a sitting that is over saves nothing in the next
                if !began.now() {
                    return Err("locked".into());
                }
                // read before the salt is saved: unreadable stops here
                self.ai_load_keys().for_write(Vec::new())?;
                let sealed = keys::seal(self, &key)?;
                change_keys(self, |all| all.push(sealed.clone()))?;
                Ok(json!({ "key": key.view(), "models": models }))
            }
            Some("removeKey") => {
                let id = action["id"].as_str().ok_or("which key")?;
                // a removal is kept as a mark, so another device's older copy cannot bring the key back
                change_keys(self, |all| {
                    for k in all.iter_mut().filter(|k| k.id == id) {
                        k.removed.get_or_insert(now());
                        k.secret.clear();
                    }
                })?;
                self.behind(APP, |s| clear(s.device()));
                Ok(json!({ "ok": true }))
            }
            // `open`: OpenAI's address for the system's browser, which the window never sees
            Some("chatgptSignIn") => Ok(json!({ "open": chatgpt::sign_in(self)? })),
            Some("chatgptCancel") => chatgpt::cancel(self),
            Some("chatgptAccept") => chatgpt::accept(self),
            Some("chatgptSignOut") => chatgpt::sign_out(self),
            // a page an answer cites, pressed: the shell opens it, and only what the chat has
            Some("openSource") => {
                let (chat, id, url) = (str_of(action, "chat").ok_or("which chat")?, str_of(action, "id").ok_or("which answer")?, action["url"].as_str().ok_or("which page")?);
                let ch = self.ai_chat(&chat)?;
                let writing = held(&ai().writing).iter().any(|w| w.chat == chat && held(&w.record).id == id && held(&w.record).sources.iter().any(|s| s.url == url));
                if !writing && !ch.records.get(&id).is_some_and(|r| r.sources.iter().any(|s| s.url == url)) {
                    return Err("not a page this answer cites".into());
                }
                Ok(json!({ "open": url }))
            }
            Some("chatgptSeen") => chatgpt::seen(self),
            Some("models") if action["key"] == api::ID => chatgpt::models(self),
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
            Some("chats") => Ok(json!({ "chats": self.ai_chats()?, "projects": projects::list(self)? })),
            // this device's model: its download, and loaded before it is asked
            Some("get") => local::get(self, action["model"].as_str().unwrap_or("")),
            Some("pause") => local::pause(),
            Some("removeModel") => local::remove(self, action["model"].as_str().unwrap_or("")),
            Some("warm") => local::warm(self),
            // an answer read aloud by the system's speech service, where the window has no voice of its own
            #[cfg(target_os = "linux")]
            Some("voices") => Ok(json!({ "voices": aloud::voices() })),
            #[cfg(target_os = "linux")]
            Some("say") => aloud::say(self, action["run"].as_u64().ok_or("which reading")?, action["module"].as_str().unwrap_or(""), action["voice"].as_str().unwrap_or(""), action["text"].as_str().ok_or("nothing to say")?),
            #[cfg(target_os = "linux")]
            Some("hush") => {
                aloud::hush(action["run"].as_u64().ok_or("which reading")?);
                Ok(json!({ "ok": true }))
            }
            #[cfg(not(target_os = "linux"))]
            Some("voices") => Ok(json!({ "voices": [] })),
            Some("read") => self.ai_read(action),
            Some("readStop") => {
                local::stop_reading();
                Ok(json!({ "ok": true }))
            }
            Some(what @ ("boxOn" | "boxOff" | "boxGet" | "boxStop" | "boxRemove")) => boxes::model(self, action["box"].as_str().ok_or("which box")?, &what[3..].to_lowercase()),
            Some("open") => {
                let id = action["chat"].as_str().ok_or("which chat")?;
                let ch = self.ai_chat(id)?;
                Ok(json!({ "meta": self.ai_meta(id), "records": ch.records.values().collect::<Vec<_>>(), "leaf": ch.latest_leaf().map(|r| r.id.clone()),
                    "writing": held(&ai().writing).iter().filter(|w| w.chat == id).map(|w| held(&w.record).clone()).collect::<Vec<_>>() }))
            }
            Some("send") => self.ai_send(action),
            Some("keep") => files::keep(self, action),
            Some(what @ ("shareSee" | "share")) => share::handle(self, what, action),
            Some("stop") => {
                let id = action["id"].as_str().ok_or("which answer")?;
                stop_answers(|w| held(&w.record).id == id);
                Ok(json!({ "ok": true }))
            }
            Some(what) if what.starts_with("memory") => memory::handle(self, what, action),
            Some(what) if what.starts_with("project") => projects::handle(self, what, action),
            Some("rename") | Some("pin") => {
                let id = action["chat"].as_str().ok_or("which chat")?;
                still_there(self, id)?;
                let mut m = self.ai_load_meta(id).for_write(Meta::default())?;
                if let Some(t) = action["title"].as_str() {
                    m.title = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
                    m.named = true;
                    if m.title.is_empty() {
                        return Err("Give it a name".into());
                    }
                }
                if action.get("pin").is_some() {
                    m.pin = serde_json::from_value(action["pin"].clone()).map_err(|_| "the pin")?;
                }
                // into a project, or ("") out of it
                if let Some(p) = action["project"].as_str() {
                    if !p.is_empty() {
                        projects::there(self, p)?;
                    }
                    m.folder = p.into();
                }
                m.at = now();
                self.ai_write(&chat::meta_path(id).ok_or("not a chat")?, &serde_json::to_vec(&m).map_err(|e| e.to_string())?)?;
                Ok(json!({ "meta": m }))
            }
            // marked at once, and gone from the lists; its files go behind the window, with
            // every version of them
            Some("delete") => {
                let id = action["chat"].as_str().filter(|i| chat::id_ok(i)).ok_or("which chat")?;
                stop_answers(|w| w.chat == id);
                self.ai_write(&format!("{}{id}", chat::GONE), b"{}")?;
                // before its files are cleared: let go after that, it stays until the next sync
                let_go(self, &draft_name(id).ok_or("which chat")?)?;
                self.behind(APP, |s| clear(s.device()));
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
            // its words, for the page to give with a message; nothing is kept
            Some("readFile") => {
                files::read(action)
            }
            Some("dropped") => files::take(self),
            Some("endpoint") => endpoint::set(self, action["on"].as_bool().unwrap_or(false)),
            // hearing and speaking on the device come with Dictation's runtime
            Some("voice") => Err("Voice comes with Dictation on this device".into()),
            _ => Err("not an AI action".into()),
        }
    }

    /// A long message still being typed, read by this device's model before it is sent. Nothing of it is kept
    /// here, and the model has it as it has a chat: until a lock, or until it is let go
    fn ai_read(&self, action: &Value) -> Result<Value, String> {
        let text = action["text"].as_str().filter(|t| t.len() <= MOST_TEXT).ok_or("no text to read")?;
        if !self.ai_settings().on {
            return Err("Turn AI on first".into());
        }
        let chat_id = action["chat"].as_str().filter(|c| chat::id_ok(c)).ok_or("which chat")?.to_string();
        let mut ch = self.ai_chat(&chat_id)?;
        let q = Record { id: chat::new_id(), parent: str_of(action, "parent").filter(|p| chat::id_ok(p)), role: Role::User, parts: vec![Part::Text { text: text.into() }], files: given(action)?, tool_calls: vec![], tool_call_id: None, provenance: None, sources: vec![], things: None, from: vec![], without: None, projects: vec![], error: None, at: now(), unfinished: false };
        let id = q.id.clone();
        ch.add(q);
        let mut meta = self.ai_meta(&chat_id);
        begun_in(&mut meta, action);
        let settings = self.ai_settings();
        let ch = ch.only(&id, &|app| things::may_go(&settings, &Limit::default(), false, app)).0;
        let mut messages = Project { remembered: memory::texts(&memory::of(self, &settings, &Limit::default(), &seen(action))?), ..projects::of(self, &meta)? }.messages(&ch, &id, Some(HERE));
        unseen(&mut messages);
        local::read(self, messages, limits(), move |far| tell(&json!({ "reading": { "chat": chat_id, "far": far.map(|(n, all)| f64::from(n) / f64::from(all.max(1))) } })))
    }

    /// A message sent: kept at once, answered behind, streamed to the window
    fn ai_send(&self, action: &Value) -> Result<Value, String> {
        // `ago`: how long the page had it before it came here
        let pressed = Instant::now().checked_sub(Duration::from_millis(action["ago"].as_u64().unwrap_or(0).min(60_000))).unwrap_or_else(Instant::now);
        let text = action["text"].as_str().unwrap_or("");
        if text.len() > MOST_TEXT {
            return Err("the message is too long".into());
        }
        let files = given(action)?;
        let mut parts = vec![];
        if !text.trim().is_empty() {
            parts.push(Part::Text { text: text.to_string() });
        }
        let images = action["images"].as_array().map(Vec::as_slice).unwrap_or_default();
        if images.len() > MOST_IMAGES {
            return Err(format!("at most {MOST_IMAGES} pictures"));
        }
        for img in images {
            let mime = img["mime"].as_str().filter(|m| ["image/png", "image/jpeg", "image/webp", "image/gif"].contains(m)).ok_or("pictures are PNG, JPEG, WebP or GIF")?;
            let data = img["data"].as_str().filter(|d| d.len() <= MOST_IMAGE * 4 / 3 + 4).ok_or("a picture too large")?;
            parts.push(Part::Image { mime: mime.into(), data: data.into() });
        }
        if parts.iter().map(|p| if let Part::Image { data, .. } = p { data.len() } else { 0 }).sum::<usize>() > MOST_OF_IMAGES {
            return Err("these pictures are too large for one message".into());
        }
        let chat_id = match action["chat"].as_str() {
            Some(c) if chat::id_ok(c) => c.to_string(),
            Some(_) => return Err("not a chat".into()),
            None => chat::new_id(),
        };
        let parent = str_of(action, "parent").filter(|p| chat::id_ok(p));
        let regenerate = action["regenerate"].as_bool().unwrap_or(false);
        if !self.ai_settings().on {
            return Err("Turn AI on first".into());
        }
        let mut ch = self.ai_chat(&chat_id)?;
        let mut meta = self.ai_load_meta(&chat_id).for_write(Meta::default())?;
        if let Some(pin) = action.get("pin").filter(|p| !p.is_null()) {
            meta.pin = serde_json::from_value(pin.clone()).map_err(|_| "the pin")?;
        }
        if let Some(t) = action["thorough"].as_bool() {
            meta.thorough = t;
        }
        if let Some(s) = action["search"].as_bool() {
            meta.search = s;
        }
        if let Some(t) = action["things"].as_bool() {
            meta.things = t;
        }
        if begun_in(&mut meta, action) {
            projects::there(self, &meta.folder)?;
        }
        // before the question is kept: one that cannot be read refuses it
        let seen = seen(action);
        meta.no_memory = seen == Seen::LeftOut;
        let go = memory::of(self, &self.ai_settings(), &meta.pin, &seen)?;
        let project = Project { remembered: memory::texts(&go), ..projects::of(self, &meta)? };
        // a provider's model is named; with none, the most private route that answers
        if meta.pin.provider.is_some() && meta.pin.model.as_deref().is_none_or(str::is_empty) {
            return Err("Pick a model for this chat".into());
        }
        if meta.pin.provider.as_deref() == Some(api::ID) {
            chatgpt::ready(self)?;
            if parts.iter().any(|p| matches!(p, Part::Image { .. })) {
                return Err("ChatGPT takes no pictures from apps".into());
            }
        }
        if meta.pin.provider.is_none() {
            if local::candidates(self).is_empty() && boxes::candidates(self).is_empty() && meta.pin.routes.is_none() {
                return Err("Download a model or add a provider key first".into());
            }
            if parts.iter().any(|p| matches!(p, Part::Image { .. })) {
                return Err("This model reads text only".into());
            }
        }
        // the question kept first (unless the last answer is asked again)
        let question_id = if regenerate {
            parent.clone().ok_or("which question")?
        } else {
            if parts.is_empty() && files.is_empty() {
                return Err("an empty message".into());
            }
            let q = Record { id: chat::new_id(), parent: parent.clone(), role: Role::User, parts, files, tool_calls: vec![], tool_call_id: None, provenance: None, sources: vec![], things: None, from: vec![], without: None, projects: vec![], error: None, at: now(), unfinished: false };
            self.ai_write(&chat::record_path(&chat_id, &q.id).ok_or("not a chat")?, &q.bytes())?;
            ch.add(q.clone());
            q.id
        };
        memory::were_shown(self, &go)?;
        if meta.title.is_empty() {
            meta.title = ch.title();
        }
        meta.at = now();
        self.ai_write(&chat::meta_path(&chat_id).ok_or("not a chat")?, &serde_json::to_vec(&meta).map_err(|e| e.to_string())?)?;
        // the words are in the chat now
        if let Some(draft) = draft_name(&chat_id) {
            let _ = let_go(self, &draft);
        }
        let answer_id = chat::new_id();
        let r = Record { id: answer_id.clone(), parent: Some(question_id.clone()), role: Role::Assistant, parts: vec![], files: vec![], tool_calls: vec![], tool_call_id: None, provenance: None, sources: vec![], things: None, from: vec![], without: None, projects: vec![], error: None, at: now(), unfinished: true };
        write(self, &chat_id, &ch, &meta, &project, r, pressed)?;
        Ok(json!({ "chat": chat_id, "question": question_id, "answer": answer_id, "meta": meta }))
    }
}

/// The same for a message read before it is sent and for its answer: the room left for one decides what is read
fn limits() -> Limits {
    Limits { max_output: 16_000, ..Default::default() }
}

/// The remembered lines that go with a question, as the page has them; none given: they are left out of the chat
fn seen(action: &Value) -> Seen {
    let Some(all) = action["memory"].as_array() else { return Seen::LeftOut };
    Seen::Beside(all.iter().filter_map(|l| Some((str_of(l, "id")?, str_of(l, "text")?))).collect())
}

/// What goes with an answer gone on with: as it was asked
fn inside(d: &Device, meta: &Meta) -> Result<Project, String> {
    let seen = if meta.no_memory { Seen::LeftOut } else { Seen::Before };
    Ok(Project { remembered: memory::texts(&memory::of(d, &d.ai_settings(), &meta.pin, &seen)?), ..projects::of(d, meta)? })
}

/// A chat not begun yet is in the project it is written in. True: it was put into one
fn begun_in(meta: &mut Meta, action: &Value) -> bool {
    let new = meta.at == 0;
    if let Some(p) = str_of(action, "project").filter(|p| new && chat::id_ok(p)) {
        meta.folder = p;
        return true;
    }
    false
}

/// The tokens a chat's files may take: a provider reads all of them
fn room(pin: &Limit) -> Option<usize> {
    pin.provider.is_none().then_some(HERE)
}

/// Whether pictures go to who answers: to a provider asked with a key
fn looks(pin: &Limit) -> bool {
    pin.provider.as_deref().is_some_and(|p| p != api::ID)
}

/// A chat with pictures gone on with by a model that takes none: they stay here, and it is told that they were there
fn unseen(messages: &mut [Message]) {
    for p in messages.iter_mut().flat_map(|m| m.parts.iter_mut()).filter(|p| matches!(p, Part::Image { .. })) {
        *p = Part::Text { text: "[A picture that you can't see]\n".into() };
    }
}

/// The files the page gives with a message, as `readFile` gave them to it
fn given(action: &Value) -> Result<Vec<File>, String> {
    let all: Vec<File> = action.get("files").filter(|f| !f.is_null()).map_or(Ok(vec![]), |f| serde_json::from_value(f.clone())).map_err(|_| "the files")?;
    if all.len() > MOST_FILES {
        return Err(format!("at most {MOST_FILES} files"));
    }
    if all.iter().any(|f| f.text.chars().count() > files::MOST_WORDS || f.name.chars().count() > 255) {
        return Err("a file too long".into());
    }
    Ok(all)
}

/// How often an answer is saved while it is written, against a crash; a lock saves it as it is
const KEPT_EVERY: Duration = Duration::from_secs(5);

/// What the person's things are looked through for: the question, and after a
/// short one ("and when?") the one before it too
fn asked(ch: &Chat, question: &str) -> String {
    let words = |r: &Record| r.message().joined();
    let Some(q) = ch.records.get(question) else { return String::new() };
    let mut all = words(q);
    if all.split_whitespace().count() < 6 {
        let before = |r: &Record| r.parent.as_ref().and_then(|p| ch.records.get(p));
        if let Some(earlier) = before(q).and_then(before) {
            all.push(' ');
            all.push_str(&words(earlier));
        }
    }
    all
}

/// The answer `r` written, or gone on with, behind the window: its words told
/// as they come, and saved whole at the end
fn write(d: &Device, chat_id: &str, ch: &Chat, meta: &Meta, project: &Project, r: Record, pressed: Instant) -> Result<(), String> {
    let pin = meta.pin.clone();
    let level = if meta.thorough { Level::Thorough } else { Level::Quick };
    // never both: what a mail or a file says could make the model put another one's words into a search
    let (search, own_things) = (meta.search && !meta.things, meta.things);
    let question = r.parent.clone().ok_or("which question")?;
    let asked = asked(ch, &question);
    let so_far = r.message().joined();
    if !so_far.is_empty() {
        // nor is one made from what was turned off since gone on with
        let settings = d.ai_settings();
        if pin.provider.is_some() || !r.from.iter().all(|app| things::may_go(&settings, &pin, false, app)) {
            // a provider would be asked, and paid, for the whole answer again: that is the person's to say
            let cut = Record { unfinished: false, error: Some("Cut short when Commonty was locked".into()), ..r };
            d.ai_write(&chat::record_path(chat_id, &cut.id).ok_or("not a chat")?, &cut.bytes())?;
            tell(&json!({ "chat": chat_id, "id": cut.id, "done": cut }));
            return Ok(());
        }
    }
    let begun = (!so_far.is_empty()).then(|| r.message());
    let (ch, mut project) = (ch.clone(), project.clone());
    let name = chat::record_path(chat_id, &r.id).ok_or("not a chat")?;
    let on = copies(d, &name)?.1;
    let sitting = Begun::now(d)?;
    let w = Arc::new(Writing { chat: chat_id.into(), sitting, record: Mutex::new(r), on: Mutex::new(on), stop: Mutex::new(None) });
    let settings = d.ai_settings();
    held(&ai().writing).push(w.clone());
    let w2 = w.clone();
    // for this sitting, on a thread of its own (the device's `behind`): not begun while locked
    let began = d.behind(APP, move |s| {
        let (d, w) = (s.device(), w2);
        note_writing(d);
        let id = held(&w.record).id.clone();
        let (keys, model) = (d.ai_keys(), pin.model.clone().filter(|_| pin.provider.is_some()));
        if pin.routes.as_deref() == Some(&[Route::Own]) {
            boxes::wait_for(s, &|| held(&w.stop).is_none());
        }
        let mut cands = candidates(d, &keys, model.as_deref());
        if let Some(model) = model.as_deref().filter(|_| pin.provider.as_deref() == Some(api::ID)) {
            cands.push(at_provider(api::ID, model));
        }
        let mut pin = pin;
        here_first(&mut pin, &cands);
        let http = Timed { pressed, asked: OnceLock::new(), answered: Mutex::default() };
        let runner = AppRunner { device: d, remember: true, keys: &keys, http: &http };
        let (mut thinks, mut word) = (None, None);
        let mut said = so_far;
        if !said.is_empty() {
            tell(&json!({ "chat": w.chat, "id": id, "whole": said }));
        }
        let mut kept = Instant::now();
        let mut passages = vec![];
        if own_things {
            tell(&json!({ "chat": w.chat, "id": id, "looking": true }));
            passages = things::passages(s, &settings, &pin, &asked, &|| held(&w.stop).is_none());
            tell(&json!({ "chat": w.chat, "id": id, "looking": false }));
        }
        // as they are now: an app turned off while its things were looked through gives nothing
        let settings = if own_things { d.ai_settings() } else { settings };
        let allowed = |app: &str| things::may_go(&settings, &pin, search, app);
        let (ch, mut from, left) = ch.only(&question, &allowed);
        if !allowed(memory::NAME) {
            project.remembered.clear();
        }
        let mut messages: Vec<Message> = project.messages(&ch, &question, room(&pin));
        if !looks(&pin) {
            unseen(&mut messages);
        }
        messages.extend(begun);
        // before anything is asked: an answer cut short holds them too
        for p in passages.iter().filter(|p| allowed(&p.service)) {
            if !from.contains(&p.service) {
                from.push(p.service.clone());
            }
        }
        // an answer can say a line again
        if !project.remembered.is_empty() && !from.iter().any(|a| a == memory::NAME) {
            from.push(memory::NAME.into());
        }
        let without = (!left.is_empty()).then_some(Without { apps: left, search: search && pin.provider.is_some() });
        if without.is_some() {
            tell(&json!({ "chat": w.chat, "id": id, "without": without }));
        }
        {
            let mut r = held(&w.record);
            // one gone on with keeps what its first words were made from
            from.extend(r.from.iter().filter(|a| !from.contains(a)).cloned().collect::<Vec<_>>());
            (r.from, r.without) = (from, without);
            if let Some(used) = project.used() {
                used.into(&mut r.projects);
            }
        }
        if own_things && passages.is_empty() {
            if let Some(m) = messages.iter_mut().rfind(|m| m.role == Role::User) {
                m.parts.insert(0, Part::Text { text: format!("({NOTHING})\n") });
            }
        }
        let found = things::names(&passages);
        let ask = Ask { settings: &settings, limit: &pin, candidates: &cands, max_wait: 30.0, messages, passages, tools: vec![], limits: Limits { level: Some(level), search, ..limits() } };
        // stopped or locked while the things were looked through: nothing is asked of anyone. (A lock ends the
        // sitting before it stops the answers)
        let stopped = held(&w.stop).is_some() || !s.now();
        let result = (!stopped).then(|| engine::answer(ask, &runner, &mut |e| {
            // once stopped, by the person or a lock, nothing more is added
            let stop = held(&w.stop);
            if stop.is_some() {
                return Flow::Stop;
            }
            if let Some(text) = match &e { Event::Text { text } if !text.is_empty() => Some(text), _ => None } {
                word.get_or_insert_with(|| pressed.elapsed());
                said.push_str(text);
                held(&w.record).parts = vec![Part::Text { text: said.clone() }];
                tell(&json!({ "chat": w.chat, "id": id, "text": text }));
            }
            if e == Event::Thinking && thinks.is_none() {
                thinks = Some(pressed.elapsed());
                tell(&json!({ "chat": w.chat, "id": id, "thinking": true }));
            }
            if e == Event::Searching {
                tell(&json!({ "chat": w.chat, "id": id, "searching": true }));
            }
            if let Event::Source { url, title } = &e {
                let source = Source { url: url.clone(), title: title.clone() };
                tell(&json!({ "chat": w.chat, "id": id, "source": source }));
                held(&w.record).sources.push(source);
            }
            if let Event::Reading { read, all } = e {
                tell(&json!({ "chat": w.chat, "id": id, "far": f64::from(read) / f64::from(all.max(1)) }));
            }
            drop(stop);
            if kept.elapsed() > KEPT_EVERY {
                kept = Instant::now();
                if let Err(e) = w.keep(d) {
                    eprintln!("AI: {e}");
                }
            }
            Flow::Go
        }));
        http.log(d, &pin, &keys, level, [("thinks", thinks), ("first word", word), (if matches!(result, Some(Ok(_))) { "whole" } else { "failed" }, Some(pressed.elapsed()))]);
        // the lock kept what there was, and the next unlock goes on from it
        if *held(&w.stop) == Some(Why::Locked) || !s.now() {
            return;
        }
        {
            let mut r = held(&w.record);
            r.unfinished = false;
            match result {
                None => {}
                Some(Ok(a)) => {
                    r.things = own_things.then(|| things::sent(&found, &a.provenance));
                    r.provenance = Some(a.provenance);
                }
                Some(Err(e)) => r.error = Some(e.to_string()),
            }
        }
        // a chat deleted meanwhile is not written again
        let deleted = gone(d).is_ok_and(|g| g.contains(&w.chat));
        let kept = if deleted { Ok(()) } else { w.keep(d) };
        held(&ai().writing).retain(|x| !Arc::ptr_eq(x, &w));
        tell(&json!({ "chat": w.chat, "id": id, "done": *held(&w.record), "kept": kept.err() }));
        note_writing(d);
        // asked again now that it is off the list: deleted since, clearing left it to this answer
        if gone(d).is_ok_and(|g| g.contains(&w.chat)) {
            clear(d);
        }
    });
    if !began {
        held(&ai().writing).retain(|x| !Arc::ptr_eq(x, &w));
        return Err("Commonty is locked".into());
    }
    Ok(())
}

const DRAFTS: &str = "ai/drafts/";

/// Where a chat's words typed and not sent are
fn draft_name(chat_id: &str) -> Option<String> {
    chat::id_ok(chat_id).then(|| format!("{DRAFTS}{chat_id}"))
}

/// The next new chat: one that has words typed and no message yet, or a new
/// one. It has its id before its first word, so its draft is its own and goes
/// with it
fn next_chat(d: &Device) -> Result<String, String> {
    let (begun, gone) = (names(d, "ai/chats/")?, gone(d)?);
    for n in names(d, DRAFTS)? {
        let id = &n[DRAFTS.len()..];
        let folder = chat::chat_folder(id);
        if folder.is_some_and(|f| !begun.iter().any(|b| b.starts_with(&f))) && !gone.contains(id) && d.saves(APP).read(&n)?.is_some_and(|t| !t.bytes.is_empty()) {
            return Ok(id.into());
        }
    }
    Ok(chat::new_id())
}

/// The window's `ai` command
pub fn handle(d: &Device, action: &Value) -> Result<Value, String> {
    // typed words are saved locked or not: the page hands over the last of them as it goes
    if action["do"] == "draft" {
        let id = action["chat"].as_str().filter(|c| chat::id_ok(c)).ok_or("which chat")?;
        let name = draft_name(id).ok_or("which chat")?;
        // a last save under way as its chat was deleted leaves nothing behind
        if d.saves(APP).read(&format!("{}{id}", chat::GONE)).is_ok_and(|m| m.is_some()) {
            return Err("this chat was deleted".into());
        }
        let text = action["text"].as_str().ok_or("no text")?;
        if text.len() > MOST_TEXT {
            return Err("the message is too long".into());
        }
        let on = action["on"].as_str().map(str::parse).transpose()?;
        let stamp = d.saves(APP).save(&name, text.as_bytes(), on).map_err(|e| e.to_string())?;
        return Ok(json!({ "on": stamp.to_string() }));
    }
    if action["do"] == "drafted" {
        let id = action["chat"].as_str().map_or_else(|| next_chat(d), |c| Ok(c.into()))?;
        let t = d.saves(APP).read(&draft_name(&id).ok_or("which chat")?)?;
        return Ok(t.map_or(json!({ "chat": id, "text": "", "on": null }), |t| json!({ "chat": id, "text": String::from_utf8_lossy(&t.bytes), "on": t.stamp.to_string() })));
    }
    d.ai(action)
}

fn app_view(k: &AppKey) -> Value {
    json!({ "id": k.id, "name": k.name, "limit": k.limit, "dailyCap": k.daily_cap, "made": k.made, "lastUsed": k.last_used, "lastProgram": k.last_program })
}

// a device's end-to-end helpers are Unix's (app/device/src/lib.rs)
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn pictures_go_only_to_a_provider_asked_with_a_key() {
        let to = |p: Option<&str>| looks(&Limit { provider: p.map(Into::into), ..Limit::default() });
        assert_eq!([to(Some("k1")), to(Some(api::ID)), to(None)], [true, false, false]);
        let mut m = vec![Message { parts: vec![Part::Image { mime: "image/png".into(), data: "AAAA".into() }, Part::Text { text: "what?".into() }], ..Message::text(Role::User, "") }];
        unseen(&mut m);
        assert!(!m[0].has_images() && m[0].joined().ends_with("what?"), "{m:?}");
    }
    use commonty_app_device::testing::{alone, PIN};

    // A removal that lands between another change's read and its write stays
    #[test]
    fn a_key_removed_while_another_is_added_stays_removed() {
        register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let key = |id: &str| Key { id: id.into(), provider: "openai".into(), name: id.into(), secret: "sealed".into(), base: None, removed: None, added: 1 };
        change_keys(&d, |all| all.push(key("old"))).unwrap();
        let mut turns = 0;
        change_keys(&d, |all| {
            turns += 1;
            if turns == 1 {
                d.ai(&json!({ "do": "removeKey", "id": "old" })).unwrap();
            }
            all.push(key("new"));
        })
        .unwrap();
        assert_eq!(turns, 2, "changed meanwhile: read again");
        let all = d.ai_load_keys().for_write(vec![]).unwrap();
        assert_eq!(all.iter().map(|k| (k.id.as_str(), k.removed.is_some(), k.secret.as_str())).collect::<Vec<_>>(), [("old", true, ""), ("new", false, "sealed")]);
        d.lock(commonty_app_core::lock::Why::Asked);
    }
}
