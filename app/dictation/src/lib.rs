//! Dictation in the app (docs/design/dictation.md, The app): the window's
//! `dictation` command. Everything it keeps goes through the device's saves
//! under `.commonty/dictation/`, which Files does not show (docs/design/layers.md): settings, vocabulary, history,
//! the library of meetings and notes, claims, and the notes a person types
//! during a meeting, so none of it is held here as the only copy. What the
//! app holds of a sitting (a recording's audio, the loaded models, a model
//! download's progress) is in the device's memory, which a lock empties; its
//! threads (the microphone, the hotkey, a download, automatic transcription)
//! are begun with the device's `behind` and end when the sitting does. The
//! rules and every check on what the window sends are `commonty_voice::api`.
use commonty_ai_runtime::fetch::{Fetch, Https, Stoppable};
use commonty_ai_runtime::store::Store;
use commonty_app_device::device::{now, Device};
use commonty_app_device::hooks;
use commonty_app_device::saves::Saves;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_voice::api::{Api, Files, Listed};
use commonty_voice::models::{self, Role};
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use commonty_voice_portal::Pressed;
use commonty_voice_run::{Context, Ended, Finished, Kind, Recorder, NONE_KEPT};
pub use commonty_voice_run::MEETING_SECONDS;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(any(windows, target_os = "linux"))]
mod command;
#[cfg(not(target_os = "android"))]
mod host;
mod mic;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod gnome;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod known;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod wayland;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod x11;

pub(crate) const APP: &str = "dictation";
/// The answer to whoever asks while it is off
const OFF: &str = "Dictation is turned off (Settings, Apps)";
/// The notes a person types during a meeting, kept as they are typed: a file for each meeting, until the meeting is saved
const LIVE: &str = ".commonty/dictation/live/";
/// Another device's notes are left to it for this long: its meeting may still go on
const ANOTHERS: u64 = 86_400;
/// The most a file may be to be transcribed.
const MOST_FILE: u64 = 1 << 30;

/// Reads bytes of a file by range, as the window's decoder asks.
pub type Read = Arc<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + Send + Sync>;
/// Decodes a recording's sound to 16 kHz mono samples, in the containment Movies uses
/// (the window puts Movies' decoder here: one app never uses another).
pub type Decode = fn(&str, u64, Read) -> Option<Vec<f32>>;

/// What Dictation holds of a sitting: the device drops it at the lock.
#[derive(Default)]
struct Live {
    recorder: Option<Arc<Recorder>>,
    /// the model being downloaded, and how far: (role, bytes so far, bytes in all)
    download: Option<(Role, u64, u64)>,
    /// the person asked to pause the download: it stops at the next bytes, and what came is kept
    pause: Arc<std::sync::atomic::AtomicBool>,
    /// the shortcut's thread runs
    #[cfg(not(target_os = "android"))]
    hotkey: bool,
    /// open portal connections: dropped with the sitting, which ends what waits on them
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    closers: Vec<Box<dyn std::any::Any + Send>>,
    /// what the shortcut is doing, for Settings and the Record page: "on", or why it is not
    hotkey_state: String,
    /// what the desktop says the shortcut is, when it says (Wayland: the person may change it in its dialog)
    trigger: Option<String>,
    /// where the desktop lets no app set a shortcut (`gnome`): the key of the person's own, if one is set up
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    own_key: Option<Option<String>>,
    /// and that of the second, for the selected text
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    own_command: Option<String>,
    /// where the desktop gives a shortcut only to an app it has a desktop file of (`known`)
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    known: Option<known::Known>,
    /// how often that was set up or taken out here
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    asked: u64,
    /// how often the app was turned on or off in this sitting (`shortcut`)
    #[cfg(not(target_os = "android"))]
    turns: u64,
    /// the last thing that went wrong with a recording started by the shortcut, with how long it is shown
    notice: Option<(u64, String)>,
    /// the meeting being recorded: its notes and its text have this id
    meeting: Option<String>,
    /// the meetings that are over and being worked out
    working_out: Vec<String>,
    /// those kept for another try, each after what the recorder knows it by (`Recorder::end_kept`)
    kept_meetings: Vec<(String, String)>,
    /// the settings and words the last recording began with
    with: Option<(commonty_voice::settings::Account, commonty_voice::settings::Device, commonty_voice::vocab::Vocabulary)>,
    /// see `Own::turn`
    turn: Arc<std::sync::Mutex<()>>,
    /// the time the users service told in this sitting, when that was, and whether this device's clock said the same (`told`)
    told: Option<(u64, std::time::Instant, bool)>,
    /// how often `expire_daily` was begun
    expiring: u64,
    /// how often a dictation was kept in this sitting: the Record page loads its list again when it changes
    said: u64,
    /// the text typed last into another app and whether the tone left out its last full stop, where the system shows what stands before the cursor there (GNOME)
    #[cfg(target_os = "linux")]
    typed_last: Option<(String, bool, commonty_voice_portal::front::Place)>,
    /// the last recording spoken into another app's message, and when its page last asked after it: the recorder's bar
    /// leaves it to that message
    talk: Option<(u64, std::time::Instant)>,
    /// the shortcut's last recording, and the answer whether it was begun in a password field
    #[cfg(not(target_os = "android"))]
    secret: Option<(u64, host::Asked)>,
    /// that recording, and what says at once whether a password field has the keyboard now, where a system has that
    #[cfg(not(target_os = "android"))]
    guard: Option<(u64, fn() -> bool)>,
    /// the last recording of a command on another app's text (`command`): it is typed and kept nowhere
    asks: Option<u64>,
    /// the corrections (heard, written) the person does not want as a rule: not asked about again in this sitting
    unwanted: std::collections::HashSet<(String, String)>,
    /// that shortcut: "on", or why it is not; None where there is none
    command_state: Option<String>,
    /// what was taken last from another app, and how often one was
    #[cfg(any(windows, target_os = "linux"))]
    taken: Option<command::Taken>,
    #[cfg(any(windows, target_os = "linux"))]
    takes: u64,
}

impl OfSitting for Live {
    const APP: &'static str = APP;
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::DictationExt;
}

pub trait DictationExt {
    /// The window's `dictation` command; `decode` is Movies' decoder, put in by the window
    fn dictation(&self, action: &Value, decode: Decode) -> Result<Value, String>;
    /// A decoded recording's or film's sound as a transcript, with the member's own
    /// language settings and vocabulary (Movies makes subtitles from it). `still` is
    /// asked between windows: false (a lock) ends it
    fn dictation_transcribe(&self, pcm: &[f32], still: &dyn Fn() -> bool) -> Result<commonty_voice::recording::Transcribed, String>;
}

/// The member's own files, as Dictation sees them: every name is under `.commonty/dictation/`
/// and goes through the device's saves, on this device's disk when `put` returns
/// (locked too), listed as waiting until the boxes have it.
struct Own<'a> {
    device: &'a Device,
    saves: Saves,
}

impl<'a> Own<'a> {
    fn new(device: &'a Device) -> Own<'a> {
        Own { device, saves: device.saves(APP) }
    }

    /// Held while a text is put in the place of another, and while one is deleted: never both at once
    fn turn(&self) -> Arc<std::sync::Mutex<()>> {
        self.device.this_sitting().and_then(|s| s.memory(|l: &mut Live| l.turn.clone())).unwrap_or_default()
    }
}

impl Files for Own<'_> {
    fn get(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.saves.read(path)?.map(|t| t.bytes))
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        // anywhere else it would show among the person's files, or be one of them
        if !path.starts_with(commonty_voice::settings::FOLDER) {
            return Err(format!("not Dictation's: {path}"));
        }
        // typed on what is there, so another device's text is kept beside, never overwritten
        let on = self.saves.read(path)?.map(|t| t.stamp);
        self.saves.save(path, bytes, on).map(|_| ()).map_err(|e| e.to_string())
    }

    fn replace(&self, path: &str, was: &[u8], bytes: &[u8]) -> Result<bool, String> {
        let turn = self.turn();
        let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
        match self.saves.read(path)? {
            Some(t) if t.bytes == was => self.saves.save(path, bytes, Some(t.stamp)).map(|_| true).map_err(|e| e.to_string()),
            _ => Ok(false),
        }
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        if !path.starts_with(commonty_voice::settings::FOLDER) {
            return Err(format!("not Dictation's: {path}"));
        }
        let turn = self.turn();
        let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
        // one that cannot be read now is still there: said, never taken for deleted
        match self.saves.read(path)? {
            Some(t) => self.saves.remove(path, t.stamp).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    fn list(&self, prefix: &str) -> Listed {
        // what the boxes do not have yet, first: one that goes into storage meanwhile is then seen there
        let (waiting, seen) = self.saves.waiting_seen();
        let stored = self
            .device
            .with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with(prefix) && !l.conflict).map(|l| l.path.clone()).collect::<Vec<_>>()));
        let mut whole = seen && stored.is_ok();
        let mut names = stored.unwrap_or_default();
        for w in waiting {
            match w.name {
                Some(n) if n.starts_with(prefix) => names.push(n),
                Some(_) => {}
                // one that does not open may be any of them
                None => whole = false,
            }
        }
        names.sort();
        names.dedup();
        Listed { names, whole }
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Small => "small",
        Role::Base => "base",
        Role::Ears => "ears",
        Role::Projector => "projector",
        Role::Whisper => "whisper",
        Role::Brain => "brain",
        Role::Voice => "voice",
    }
}

fn role_of(s: &str) -> Option<Role> {
    [Role::Small, Role::Base, Role::Ears, Role::Whisper, Role::Brain, Role::Voice].into_iter().find(|r| role_name(*r) == s)
}

fn new_id(device: &str) -> String {
    format!("{:x}-{}-{:x}", now(), device.chars().take(6).collect::<String>(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// The flag that makes the app a worker process: the models, and nothing else.
pub const WORKER_FLAG: &str = "--commonty-voice-worker";

/// How the engine's process is started: this program again, with the flag.
fn worker_command() -> Arc<dyn Fn() -> std::process::Command + Send + Sync> {
    Arc::new(|| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| "commonty-app".into()));
        c.arg(WORKER_FLAG);
        c
    })
}

/// Whether this process was started by the shortcut the desktop holds (`gnome`): then it is that and nothing else.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub fn is_press() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == gnome::PRESS_FLAG)
}

/// Tells the running app, or the person that none runs. Returns the exit code.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub fn press_main() -> i32 {
    use commonty_voice_portal::{press, Sign};
    if press(None).unwrap_or(false) {
        return 0;
    }
    if let Ok(mut sign) = Sign::new(None, wayland::APP_ID) {
        sign.show("Dictation isn't running", "Open and unlock Commonty, then press again.", false);
        // GNOME takes a program's notices down when it ends
        std::thread::sleep(std::time::Duration::from_secs(6));
    }
    1
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
static LAYOUT: std::sync::OnceLock<gnome::Layout> = std::sync::OnceLock::new();

/// How the window's toolkit reads the keyboard's map: given once, before `register`.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub fn layout_with(read: gnome::Layout) {
    let _ = LAYOUT.set(read);
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn layout(chars: &[char]) -> Option<Vec<Vec<gnome::Sym>>> {
    LAYOUT.get().and_then(|read| read(chars))
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn of_action(action: &Value) -> Pressed {
    if action["of"] == "command" { Pressed::Command } else { Pressed::Dictate }
}

/// What the button in Settings does where the shortcut needs one, and its opposite: the shortcut of the person's own with `key`
/// (`gnome`), or the desktop file (`known`).
#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn set_shortcut(device: &Device, set: bool, key: Option<&str>, of: Pressed) -> Result<Value, String> {
    let s = sitting(device)?;
    let (own, known) = s.memory(|l: &mut Live| (l.own_key.is_some(), l.known)).ok_or("locked")?;
    if own {
        let key = if set { Some(key.ok_or("which key")?) } else { None };
        match key {
            Some(k) => gnome::set_up(&gnome::Gsettings, of, k)?,
            None => gnome::remove(&gnome::Gsettings, of)?,
        }
        // nothing answers the second without the first
        if key.is_none() && of == Pressed::Dictate {
            gnome::remove(&gnome::Gsettings, Pressed::Command)?;
        }
        s.memory(|l: &mut Live| {
            match of {
                Pressed::Dictate => l.own_key = Some(key.map(String::from)),
                Pressed::Command => l.own_command = key.map(String::from),
            }
            l.asked += 1;
        });
        return Ok(json!({ "key": key }));
    }
    if known.is_none() {
        return Err("This desktop has no shortcut to set up".into());
    }
    let at = known::path().ok_or("Your home folder is not known")?;
    if set { known::set_up(&at, &gnome::program()?)? } else { known::remove(&at)? }
    // the desktop is asked again: a shortcut it gave ends with its connection
    let closers = s.memory(|l: &mut Live| {
        l.known = Some(known::Known { set, works: set });
        l.asked += 1;
        l.turns += 1;
        std::mem::take(&mut l.closers)
    });
    drop(closers);
    Ok(json!({ "ok": true }))
}

/// GNOME, where many apps say which field is for a password (`wayland::Alone`)
fn some_say(l: &Live) -> bool {
    #[cfg(target_os = "linux")]
    return l.own_key.is_some();
    #[cfg(not(target_os = "linux"))]
    {
        let _ = l;
        false
    }
}

/// What Settings shows of it: none where the desktop lets the app set its shortcut.
fn own_key(l: &Live) -> Value {
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return match (&l.own_key, l.known) {
        (Some(k), _) => json!({ "key": k, "keys": gnome::KEYS, "command": l.own_command }),
        (None, Some(k)) => json!({ "file": known::path().map(|p| known::shown(&p)), "set": k.set, "works": k.works }),
        (None, None) => Value::Null,
    };
    #[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
    {
        let _ = l;
        Value::Null
    }
}

/// What the app does when it is started with the worker flag (the first thing it does): serve the engine on
/// standard input and output. Returns the exit code.
pub fn worker_main() -> i32 {
    commonty_voice_run::serve_worker()
}

/// Whether this process was started as the engine's worker.
pub fn is_worker() -> bool {
    std::env::args().nth(1).as_deref() == Some(WORKER_FLAG)
}

/// This device's short name, from its key
fn device_id(device: &Device) -> Result<String, String> {
    device
        .with_client(|c| Ok(c.device_key().public()))
        .map(|k| hex::encode(k).chars().take(16).collect::<String>())
        .map_err(|_| "locked".to_string())
}

fn models_dir(device: &Device) -> PathBuf {
    device.dir.join("dictation-models")
}

/// Tells the person what went wrong with something the shortcut started: nowhere else would they hear of it
fn notice(device: &Device, message: String) {
    // shown for a minute, then it is old news
    notice_until(device, now() + 60, message);
}

fn notice_until(device: &Device, until: u64, message: String) {
    eprintln!("dictation: {message}");
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.notice = Some((until, message))));
}

/// Says what the shortcut is doing (`Live::hotkey_state`); a phone has none
#[cfg(not(target_os = "android"))]
fn hotkey_state(device: &Device, state: &str) {
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.hotkey_state = state.to_string()));
}

/// The same of the command shortcut
#[cfg(any(windows, target_os = "linux"))]
fn command_state(device: &Device, state: Option<String>) {
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.command_state = state));
}

/// Whether the person has Dictation on (Settings, Apps): nothing of it runs by itself, and it answers nobody, while it is off
fn on(device: &Device) -> bool {
    device.app_on(APP)
}

/// What runs behind the window goes on only while this holds: unlocked, and on
fn working(sitting: &Sitting) -> bool {
    sitting.now() && on(sitting.device())
}

/// Holds the shortcut with `run`, a system's own, once in a sitting, until the lock or until Dictation is turned off. It may see that
/// seconds late, in the next sitting: it ends no recording then. The lock does (`Watched`), and `end`
#[cfg(not(target_os = "android"))]
fn shortcut(device: &Device, run: fn(&Sitting)) {
    let Ok(s) = sitting(device) else { return };
    if s.memory(|l: &mut Live| on(device) && !std::mem::replace(&mut l.hotkey, true)) != Some(true) {
        return;
    }
    device.behind(APP, move |sitting| {
        let turns = || sitting.memory(|l: &mut Live| l.turns);
        loop {
            let before = turns();
            run(sitting);
            // turned off and on again before `run` saw it: the shortcut is held again here
            let again = sitting.memory(|l: &mut Live| {
                l.hotkey = Some(l.turns) != before && on(sitting.device());
                l.hotkey
            });
            if again != Some(true) {
                return;
            }
        }
    });
}

fn sitting(device: &Device) -> Result<Sitting, String> {
    device.this_sitting().ok_or_else(|| "locked".to_string())
}

/// Nothing is recorded that nothing here could recognise: said before the person speaks, not after
fn can_hear(device: &Device) -> Result<(), String> {
    let store = Store::new(&models_dir(device)).map_err(|e| e.to_string())?;
    if models::hears(&store, &[]).is_some() {
        return Ok(());
    }
    Err(NO_MODEL.into())
}

const NO_MODEL: &str = "Dictation needs its speech model first: download it on the Record page";

/// The model came: that it was missing is said no more
fn model_came(sitting: &Sitting) {
    let _ = sitting.memory(|l: &mut Live| {
        if l.notice.as_ref().is_some_and(|(_, said)| said == NO_MODEL) {
            l.notice = None;
        }
    });
}

/// The recorder of this sitting, made when first asked for, and never while Dictation is off: what still ran when it
/// was turned off makes none again
fn recorder(device: &Device) -> Result<Arc<Recorder>, String> {
    let s = sitting(device)?;
    let d = device.clone();
    s.memory(|l: &mut Live| {
        if !on(&d) {
            return Err(OFF.to_string());
        }
        Ok(l.recorder
            .get_or_insert_with(|| {
                let r = Recorder::new(Arc::new(mic::Microphone::new(d.clone())));
                // the models run in a process of their own, which is ended and started again if it stops answering
                r.supervise(&models_dir(&d), worker_command());
                Arc::new(r)
            })
            .clone())
    })
    .unwrap_or_else(|| Err("locked".to_string()))
}

fn model_state(device: &Device) -> Result<Value, String> {
    // a phone has no engine to load one (core/ai/engine, `cpu_supported`): none is offered to download
    if cfg!(target_os = "android") {
        return Ok(json!({ "models": [] }));
    }
    let store = Store::new(&models_dir(device)).map_err(|e| e.to_string())?;
    let busy = sitting(device)?.memory(|l: &mut Live| l.download).flatten();
    // the large Whisper is shown only where the person's language needs it, the small one only until a better one is here
    let own = Own::new(device);
    let id = device_id(device)?;
    let languages = Api { files: &own, now: now(), sure: None, device: &id, mac: cfg!(target_os = "macos") }.current()?.1.languages;
    let wants_whisper = models::needs_whisper(&languages);
    let hears = models::hears(&store, &languages);
    let shown = |r: &Role| match r {
        Role::Small | Role::Base => hears.is_none_or(|h| matches!(h, Role::Small | Role::Base)),
        Role::Whisper => wants_whisper,
        // it comes with the small one
        Role::Voice => hears.is_some(),
        _ => true,
    };
    let models: Vec<Value> = [Role::Small, Role::Base, Role::Ears, Role::Whisper, Role::Voice, Role::Brain].into_iter().filter(shown).map(|role| {
        // a role is one or more files (the speech model and its audio part): shown as one, sizes and bytes together
        let files = models::files(role);
        let first = &files[0];
        let size: u64 = files.iter().map(|w| w.file.size).sum();
        let ready = models::held(&store, role);
        let kept: u64 = if ready { size } else { files.iter().map(|w| if store.path(&w.file).is_some() { w.file.size } else { store.partial_len(&w.file) }).sum() };
        let active = busy.filter(|b| b.0 == role).map(|b| b.1);
        json!({
            "role": role_name(role), "name": first.name, "licence": first.licence, "size": size,
            "ready": ready,
            // one speech model is the one thing dictation cannot do without, and the small one is enough; the others make it better
            "required": role == Role::Small && hears.is_none(),
            // what hears now, and what a person may have in its place
            "hears": Some(role) == hears,
            "instead": hears.is_some() && matches!(role, Role::Small | Role::Base),
            "note": match role { Role::Base => "faster, with more mistakes, above all when others talk nearby", Role::Small => "speech, in 99 languages. Makes many mistakes in Chinese", Role::Whisper => "fewer mistakes in the language you chose", Role::Ears => "fewer mistakes, in 30 languages. The one to choose for Chinese, with 22 dialects", Role::Voice => "finds where the speech is", _ => "tidies what you said" },
            "from": first.file.url.split('/').nth(2).unwrap_or(""),
            "got": active,
            "kept": kept,
            "paused": active.is_none() && !ready && kept > 0,
        })
    }).collect();
    Ok(json!({ "models": models }))
}

struct Source {
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Fetch for Source {
    fn open(&self, url: &str, from: u64) -> std::io::Result<Box<dyn std::io::Read + Send>> {
        Ok(Box::new(Stoppable { inner: Https::default().open(url, from)?, stop: self.stop.clone() }))
    }
}

/// Starts (or carries on) a model's download behind the window; the store hashes every byte as it comes, and
/// what came is kept when it stops, so it is fetched only once however many times it is paused.
fn model_download(device: &Device, role: Role) -> Result<Value, String> {
    let s = sitting(device)?;
    let files = models::files(role);
    let size: u64 = files.iter().map(|w| w.file.size).sum();
    let dir = models_dir(device);
    // what is already here of the role's files counts as bytes in
    let have: u64 = Store::new(&dir).map(|st| files.iter().map(|w| if st.path(&w.file).is_some() { w.file.size } else { st.partial_len(&w.file) }).sum()).unwrap_or(0);
    let taken = s.memory(|l: &mut Live| {
        if l.download.is_some() {
            return None;
        }
        l.pause.store(false, Ordering::Relaxed);
        l.download = Some((role, have, size));
        Some(l.pause.clone())
    });
    let Some(Some(stop)) = taken else { return Err("A model is already downloading".into()) };
    device.behind(APP, move |sitting| {
        let progress = |n: u64| {
            let _ = sitting.memory(|l: &mut Live| {
                if let Some(b) = l.download.as_mut() {
                    b.1 = n;
                }
            });
            // a lock ends it too, and turning Dictation off
            if !working(sitting) {
                stop.store(true, Ordering::Relaxed);
            }
        };
        let paused = stop.clone();
        let result = Store::new(&dir).map_err(|e| e.to_string()).and_then(|store| {
            // one file after the other; the bytes shown are all the role's together
            let mut before = 0u64;
            for w in models::files(role) {
                if store.path(&w.file).is_some() {
                    before += w.file.size;
                    continue;
                }
                models::get(&store, w.role, &Source { stop: stop.clone() }, &mut |n| progress(before + n)).map_err(|e| e.to_string())?;
                before += w.file.size;
            }
            models::choose(&store, role).map_err(|e| e.to_string())
        });
        match result {
            Ok(_) if can_hear(sitting.device()).is_ok() => model_came(sitting),
            // a pause is not a failure
            Err(e) if !paused.load(Ordering::Relaxed) => notice(sitting.device(), format!("The model could not be downloaded: {e}. What came is kept: press Download to carry on from there.")),
            _ => {}
        }
        let _ = sitting.memory(|l: &mut Live| l.download = None);
    });
    Ok(json!({ "started": true }))
}

/// Pauses the download: it stops at the next bytes, and what came is kept on this computer
fn model_pause(device: &Device) -> Result<Value, String> {
    let _ = sitting(device)?.memory(|l: &mut Live| {
        if l.download.is_some() {
            l.pause.store(true, Ordering::Relaxed);
        }
    });
    Ok(json!({ "paused": true }))
}

/// A meeting's notes as they were typed
struct Notes {
    device: String,
    /// when the first was typed
    at: u64,
    /// (seconds in, text)
    notes: Vec<(f32, String)>,
}

fn live_path(id: &str) -> String {
    format!("{LIVE}{id}.json")
}

/// The notes of the meeting `id`; None: none were typed. What cannot be read is an error, never "none"
fn live_notes(own: &Own, id: &str) -> Result<Option<Notes>, String> {
    let Some(t) = own.saves.read(&live_path(id))? else { return Ok(None) };
    let v: Value = serde_json::from_slice(&t.bytes).map_err(|e| e.to_string())?;
    let notes = serde_json::from_value(v["notes"].clone()).map_err(|e| e.to_string())?;
    Ok(Some(Notes { device: v["device"].as_str().unwrap_or("").into(), at: v["at"].as_u64().unwrap_or(0), notes }))
}

/// The notes of meetings that were never saved (a lock, a crash, an engine that failed): offered in the meetings list.
/// Notes whose meeting is in the library went into it: only their removal was cut off, and is done here
fn left_over(device: &Device, own: &Own, me: &str) -> Vec<(String, Notes)> {
    let current = sitting(device).ok().and_then(|s| s.memory(|l: &mut Live| l.working_out.iter().chain(&l.meeting).chain(l.kept_meetings.iter().map(|k| &k.1)).cloned().collect::<Vec<_>>())).unwrap_or_default();
    let mut out = Vec::new();
    for path in own.list(LIVE).names {
        let Some(id) = path.strip_prefix(LIVE).and_then(|n| n.strip_suffix(".json")) else { continue };
        if current.iter().any(|c| c == id) {
            continue;
        }
        // not known now: neither offered nor removed
        let Ok(saved) = own.get(&format!("{}{id}.json", commonty_voice::api::LIBRARY)) else { continue };
        if saved.is_some() {
            let _ = own.remove(&path);
            continue;
        }
        let Ok(Some(n)) = live_notes(own, id) else { continue };
        if n.device == me || now().saturating_sub(n.at) > ANOTHERS {
            out.push((id.to_string(), n));
        }
    }
    out
}

fn meeting_title(at: u64) -> String {
    format!("Meeting {}", commonty_voice::history::year_month(at).1)
}

/// Notes left over become a meeting of the library, without a transcript; removed only once that is saved
fn keep_left_over(device: &Device, api: &Api, own: &Own, id: &str) -> Result<Value, String> {
    let (id, n) = left_over(device, own, api.device).into_iter().find(|l| l.0 == id).ok_or("Those notes are not here any more")?;
    let mut m = commonty_voice::meeting::Meeting { title: meeting_title(n.at), started: n.at, id: id.clone(), lines: vec![], notes: vec![], summary: None };
    for (at, text) in &n.notes {
        m.note(*at, text);
    }
    let e = api.keep_meeting(&m)?;
    let _ = own.remove(&live_path(&id));
    Ok(json!({ "entry": e }))
}

/// Begins a recording, whoever asks for it, and sees to it that it ends where nothing more is kept
fn begin_recording(device: &Device, api: &Api, kind: Kind, microphone: Option<&str>) -> Result<u64, String> {
    let rec = recorder(device)?;
    let with = api.current()?;
    let (_, settings, vocab) = with.clone();
    // what to expect, for the words shown while the person speaks
    rec.hint(settings.languages, vocab.context(400));
    let run = rec.start(kind, microphone)?;
    // never the recorder itself: a lock drops it, and the microphone with it
    let watched = Watched(Arc::downgrade(&rec), run);
    let meeting = (kind == Kind::Meeting).then(|| new_id(api.device));
    let _ = sitting(device)?.memory(|l: &mut Live| (l.meeting, l.notice, l.with) = (meeting, None, Some(with)));
    let id = api.device.to_string();
    let begun = device.behind(APP, move |sitting| {
        while working(sitting) {
            match watched.0.upgrade() {
                // spoken into a message: dropped when its page is gone, and at the longest, where the words are in the message
                Some(r) if left_alone(sitting, run) || (r.is_full(run) && (is_talk(sitting, run) || is_command(sitting, run))) => return r.cancel_run(run),
                #[cfg(not(target_os = "android"))]
                Some(r) if guarded(sitting, Some(run)) => {
                    r.cancel_run(run);
                    return notice(sitting.device(), host::GUARDED.into());
                }
                Some(r) if r.is_full(run) => return end_full(sitting.device(), &id, run, kind),
                Some(r) if r.goes_on(run) => {}
                _ => return,
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    // no watch, and so closed again
    if begun { Ok(run) } else { Err("The recording could not begin".into()) }
}

/// The watch over a recording: no recording goes on without it. An earlier one that is still worked out may hold the recorder over a
/// lock, and the microphone with it; and a lock that comes at once leaves the watch no time to begin
struct Watched(std::sync::Weak<Recorder>, u64);

impl Drop for Watched {
    fn drop(&mut self) {
        if let Some(r) = self.0.upgrade() {
            r.cancel_run(self.1);
        }
    }
}

/// How long the page of a recording spoken into a message may be silent about it: it asks twice a second
const LEFT_ALONE: std::time::Duration = std::time::Duration::from_secs(5);

fn is_talk(sitting: &Sitting, run: u64) -> bool {
    sitting.memory(|l: &mut Live| l.talk.is_some_and(|t| t.0 == run)).unwrap_or(false)
}

fn is_command(sitting: &Sitting, run: u64) -> bool {
    sitting.memory(|l: &mut Live| l.asks == Some(run)).unwrap_or(false)
}

fn left_alone(sitting: &Sitting, run: u64) -> bool {
    sitting.memory(|l: &mut Live| l.talk.is_some_and(|t| t.0 == run && t.1.elapsed() > LEFT_ALONE)).unwrap_or(false)
}

/// A recording nobody ended, at the point where nothing more of it is kept: the microphone is closed, the text is kept
/// and typed nowhere, and the person is told, until they record again
fn end_full(device: &Device, id: &str, run: u64, kind: Kind) {
    let own = Own::new(device);
    let api = Api { files: &own, now: now(), sure: sure(device), device: id, mac: cfg!(target_os = "macos") };
    let ended = match kind {
        Kind::Dictation => format!("Dictation stopped after {} minutes, the longest it lasts.", commonty_voice::audio::MAX_SECONDS / 60),
        Kind::Meeting => format!("The meeting's recording stopped after {} hours, the longest it lasts.", MEETING_SECONDS / 3600),
    };
    let kept = match finish_recording(device, &api, id, None, false, Take::Run(run)) {
        // ended by the person at the same moment
        Err(e) if e == NOT_RECORDING => return,
        Err(e) => e,
        Ok(_) if kind == Kind::Meeting => "It is saved in Meetings.".into(),
        Ok(v) if v["kept"] == true => "What you said is in your history.".into(),
        Ok(v) if v["secret"] == true => "It was said into a password field, so it is kept nowhere.".into(),
        // the person keeps no history, but this text was never shown to them
        Ok(v) => {
            let text = v["text"].as_str().unwrap_or("");
            let entry = json!({ "id": new_id(id), "kind": "dictation", "folder": "", "title": text.chars().take(60).collect::<String>(), "text": text, "created": 0, "edited": 0 });
            match api.run(&json!({ "do": "put", "entry": entry })) {
                Ok(_) => "What you said is in Notes.".into(),
                Err(e) => format!("What you said could not be saved: {e}."),
            }
        }
    };
    notice_until(device, u64::MAX, format!("{ended} {kept}"));
}

/// Which recording is recognised
enum Take {
    /// the one going on, whatever began it: its own Stop
    Any,
    /// this one alone
    Run(u64),
    /// this one, spoken into a message of another app: its words go there and nowhere else
    Talk(u64),
    /// the one the engine could not recognise, once more
    Kept,
}

/// What the recorder says when there is nothing to end
const NOT_RECORDING: &str = "Not recording";

/// What the person is told when a recording was not recognised, and that nothing they said is lost by it
fn unheard(error: &str, kept: bool) -> String {
    let what = if error.contains("speech model is not downloaded") {
        "Dictation's speech model is not on this device yet. Open Dictation and download it.".into()
    } else if error.contains(commonty_voice_run::worker::NOT_ANSWERING) {
        "The speech engine stopped answering and was started again twice.".into()
    } else if kept {
        format!("{}.", error.trim_end_matches('.'))
    } else {
        error.to_string()
    };
    if kept { format!("{what} Your recording is kept in memory: press Try again on the Record page.") } else { what }
}

fn pair_of(p: &Value) -> (String, String) {
    let word = |k: &str| p[k].as_str().unwrap_or("").to_lowercase();
    (word("heard"), p["written"].as_str().unwrap_or("").to_string())
}

/// A dictation into history, and the Record page told of it (`Live::said`), whoever started the recording; whether it is there
fn keep(device: &Device, api: &Api, record: &commonty_voice::history::Record) -> Result<bool, String> {
    let kept = api.keep_dictation(record)?;
    if kept {
        said(device);
        device.behind(APP, expire);
    }
    Ok(kept)
}

fn said(device: &Device) {
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.said += 1));
}

/// The time as the users service told it in this sitting, with what has passed since, and whether this device's clock said the
/// same. None: not told yet
fn told(device: &Device) -> Option<(u64, bool)> {
    let (then, since, same) = sitting(device).ok()?.memory(|l: &mut Live| l.told)??;
    Some((then + since.elapsed().as_secs(), same))
}

/// The date of what is made now. Where the two agreed, the later of them: what has passed since does not count a computer's
/// sleep, and a date too early is the one that deletes too early
fn dated(told: Option<(u64, bool)>, clock: u64) -> u64 {
    match told {
        Some((t, false)) => t,
        Some((t, true)) => t.max(clock),
        None => clock,
    }
}

/// The same, where the two agreed: a time to delete by
fn sure(device: &Device) -> Option<u64> {
    told(device).filter(|t| t.1).map(|t| t.0)
}

/// The dictations whose keeping time is over, deleted. By a confirmed time alone, asked for once a day (never on the window's
/// thread): offline or with a clock that is off none is old, until a later look
fn expire(sitting: &Sitting) {
    if working(sitting) {
        let known = sitting.memory(|l: &mut Live| l.told).flatten().is_some_and(|(_, t, same)| same && t.elapsed().as_secs() < 86_400);
        if !known {
            if let Some((now, same)) = sitting.device().told_now() {
                let _ = sitting.memory(|l: &mut Live| l.told = Some((now, std::time::Instant::now(), same)));
            }
        }
        let own = Own::new(sitting.device());
        if !(Api { files: &own, now: now(), sure: sure(sitting.device()), device: "", mac: false }).expire() && working(sitting) {
            // until the next look, or the next recording
            notice_until(sitting.device(), now() + 86_400, format!("{}, past the time you keep them.", commonty_voice::api::LEFT));
        }
    }
}

/// `expire` now and once a day, until the lock or until Dictation is turned off
fn expire_daily(sitting: &Sitting) {
    // one of these goes on, however often it is begun
    let Some(mine) = sitting.memory(|l: &mut Live| { l.expiring += 1; l.expiring }) else { return };
    let mut last = 0;
    // not confirmed: again soon, then more and more rarely
    let (mut tried, mut again) = (None::<std::time::Instant>, 5);
    while working(sitting) && sitting.memory(|l: &mut Live| l.expiring) == Some(mine) {
        // by the clock: a computer that slept for days does it when it wakes
        if now().abs_diff(last) >= 86_400 && tried.is_none_or(|t| t.elapsed().as_secs() >= again) {
            expire(sitting);
            if sure(sitting.device()).is_some() {
                last = now();
            } else {
                (tried, again) = (Some(std::time::Instant::now()), (again * 2).min(900));
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

/// A recording that is over, with all that working it out needs: another one may begin meanwhile.
struct Spoken {
    // a lock drops the recorder, and then there is nothing to work out
    recorder: std::sync::Weak<Recorder>,
    ended: Ended,
    with: (commonty_voice::settings::Account, commonty_voice::settings::Device, commonty_voice::vocab::Vocabulary),
    at: u64,
    title: String,
    /// what it is saved as
    record: String,
    meeting: Option<String>,
    notes: Vec<(f32, String)>,
    /// the notes are all here
    whole: bool,
    talk: bool,
    /// whether it was said into a password field: one yes is enough, and then nothing of it is kept
    secret: Vec<Box<dyn FnOnce() -> Option<bool> + Send>>,
    /// it is typed where the keyboard is: what is kept where no field answered then waits for how that goes (`Later`)
    to_type: bool,
}

/// What is to be kept of a dictation, once it is known how its typing went: no field said whether it was for a password
struct Later(commonty_voice::history::Record, Option<commonty_voice::dictate::Tidy>);

/// Whether the recording `run`, begun by the shortcut, has a password field before it now
#[cfg(not(target_os = "android"))]
fn guarded(sitting: &Sitting, run: Option<u64>) -> bool {
    sitting.memory(|l: &mut Live| l.guard).flatten().is_some_and(|(of, now)| Some(of) == run && now())
}

fn finish_recording(device: &Device, api: &Api, id: &str, app: Option<&str>, as_heard: bool, take: Take) -> Result<Value, String> {
    let spoken = end_recording(device, api, id, as_heard, take)?;
    work_out(device, api, id, app, spoken).map(|done| done.0)
}

/// Closes the microphone, and nothing that takes long.
/// `as_heard`: no model touches the text (a session that cannot say which app has the keyboard)
fn end_recording(device: &Device, api: &Api, id: &str, as_heard: bool, take: Take) -> Result<Spoken, String> {
    // what is being said is not lost for settings that cannot be read now: those it began with
    let began = || sitting(device).ok().and_then(|s| s.memory(|l: &mut Live| l.with.clone())).flatten();
    let (mut account, settings, vocab) = api.current().or_else(|e| began().ok_or(e))?;
    if as_heard {
        account.clean_up = false;
    }
    // a date to go by later
    let at = dated(told(device), now());
    let own = Own::new(device);
    let s = sitting(device)?;
    let rec = recorder(device)?;
    let talk = matches!(take, Take::Talk(_));
    #[cfg(target_os = "android")]
    let secret = vec![];
    #[cfg(not(target_os = "android"))]
    let secret = {
        let run = match take {
            Take::Any => rec.run(),
            Take::Run(run) => Some(run),
            _ => None,
        };
        let mut asked: Vec<host::Asked> = s.memory(|l: &mut Live| l.secret.take_if(|x| Some(x.0) == run).map(|x| x.1)).flatten().into_iter().collect();
        // since it was looked last
        if guarded(&s, run) {
            asked.push(Box::new(|| Some(true)));
        }
        asked
    };
    let (ended, before) = match take {
        Take::Any => (rec.end()?, None),
        Take::Run(run) | Take::Talk(run) => (rec.end_run(run)?, None),
        Take::Kept => rec.end_kept().map(|(e, id)| (e, Some(id))).ok_or(NONE_KEPT)?,
    };
    let is_meeting = ended.kind() == Kind::Meeting;
    let meeting = s.memory(|l: &mut Live| {
        let m = match &before {
            Some(id) => l.kept_meetings.iter().position(|k| k.0 == *id).map(|at| l.kept_meetings.remove(at).1),
            None => l.meeting.take_if(|_| is_meeting),
        };
        l.working_out.extend(m.clone());
        m
    }).flatten();
    // a meeting is saved under its notes' own id, so that notes left beside a saved one are known for what they are. Notes that
    // cannot be read now stay where they are, and are offered later
    let (record, notes, whole) = match meeting.as_deref().map(|m| live_notes(&own, m)) {
        Some(Ok(n)) => (meeting.clone().unwrap_or_default(), n.map(|n| n.notes).unwrap_or_default(), true),
        _ => (new_id(id), vec![], false),
    };
    Ok(Spoken { recorder: Arc::downgrade(&rec), ended, with: (account, settings, vocab), at, title: meeting_title(at), record, meeting, notes, whole, talk, secret, to_type: false })
}

/// Keeps it in the history; whether it is there.
fn keep_now(device: &Device, api: &Api, id: &str, Later(r, tidy): Later) -> bool {
    // the words go where they were meant all the same
    let kept = keep(device, api, &r).unwrap_or_else(|e| {
        notice(device, format!("What you said was not kept in your history: {e}."));
        false
    });
    // the text goes out now; the clean-up model, if it has something to do, runs behind it and what it makes of the text
    // replaces it in history only. It is never typed over what is on the screen: the person may have written on.
    if let (Some(t), true, Ok(rec)) = (tidy, kept, recorder(device)) {
        let dir = models_dir(device);
        let id = id.to_string();
        device.behind(APP, move |sitting| {
            let Some(cleaned) = rec.tidy(&dir, &t) else { return };
            if !working(sitting) {
                return;
            }
            let device = sitting.device();
            let own = Own::new(device);
            let api = Api { files: &own, now: now(), sure: sure(device), device: &id, mac: cfg!(target_os = "macos") };
            // not if the person deleted it meanwhile
            if api.keep_tidied(&r, cleaned) == Ok(true) {
                said(device);
            }
        });
    }
    kept
}

/// Recognises it, and keeps the text, or returns it to be kept `Later`.
fn work_out(device: &Device, api: &Api, id: &str, app: Option<&str>, spoken: Spoken) -> Result<(Value, Option<Later>), String> {
    let Spoken { recorder: rec, ended, with: (mut account, settings, vocab), at, title, record, meeting, notes, whole, talk, secret, to_type } = spoken;
    if !to_type {
        // a tone is for other apps
        account.tone = Default::default();
    }
    let rec = rec.upgrade().ok_or("locked")?;
    let s = sitting(device)?;
    let own = Own::new(device);
    let ctx = Context { account: &account, device: &settings, vocab: &vocab, device_name: id, app, id: &record, title: &title, now: at, notes: &notes };
    let dir = models_dir(device);
    let done = rec.work_out(ended, &dir, &ctx);
    let said: Vec<Option<bool>> = secret.into_iter().map(|answer| answer()).collect();
    let secret = said.contains(&Some(true));
    let unsure = to_type && !secret && said.contains(&None);
    if secret {
        rec.forget_kept(&record);
    }
    // the meeting is over, unless it is kept for another try
    let over = |kept: bool| s.memory(|l: &mut Live| if let Some(m) = &meeting {
        l.working_out.retain(|w| w != m);
        if kept {
            l.kept_meetings.push((record.clone(), m.clone()));
        }
    });
    let done = match done {
        Ok(d) => d,
        Err(e) => {
            let kept = rec.keeps(&record);
            let _ = over(kept);
            return Err(unheard(&e, kept));
        }
    };
    match done {
        Finished::Dictation(d) if talk => Ok((json!({ "text": d.outcome.text }), None)),
        Finished::Dictation(d) => {
            let commonty_voice::dictate::Dictated { outcome, record, lang, tidy, stop_left_out } = *d;
            let later = record.filter(|_| !secret).map(|r| Later(r, tidy));
            let (kept, later) = match later {
                Some(l) if unsure => (false, Some(l)),
                Some(l) => (keep_now(device, api, id, l), None),
                None => (false, None),
            };
            Ok((json!({ "text": outcome.text, "raw": outcome.raw, "lang": lang, "kept": kept, "secret": secret, "stop": stop_left_out }), later))
        }
        Finished::Meeting(m) => {
            let saved = api.keep_meeting(&m);
            let _ = over(false);
            // the notes go only now that the meeting they are in is saved
            let e = saved?;
            if whole {
                let _ = own.remove(&live_path(&record));
            }
            Ok((json!({ "text": e.text, "entry": e.id }), None))
        }
    }
}

/// A file for the decoder: its length, known before a byte of it is read, and a reader of the pieces the decoder asks for
fn in_pieces(device: &Device, path: &str, most: u64) -> Result<(u64, Read), String> {
    let s = sitting(device)?;
    let size = device.with_client(|c| Ok(c.list_under(path).into_iter().find(|l| l.name == path).map(|l| l.size)))?.ok_or("That file is not here any more")?;
    if size > most {
        return Err("That file is too large to transcribe here".into());
    }
    let path = path.to_string();
    let read: Read = Arc::new(move |at, len| {
        if !s.now() {
            return Err("locked".into());
        }
        if at >= size {
            return Err("past its end".into());
        }
        commonty_app_device::plans::read(s.device(), &path, at, len.min(size - at))
    });
    Ok((size, read))
}

/// Transcribes a recording in the member's files: claimed first so two
/// computers do not both do it, decoded in Movies' containment, recognised,
/// written beside the file. `still` ends it between windows when the sitting does.
fn transcribe_file(device: &Device, api: &Api, id: &str, path: &str, decode: Decode, still: &dyn Fn() -> bool) -> Result<Value, String> {
    if !commonty_voice::recording::path_ok(path) {
        return Err("which recording".into());
    }
    let file_id = commonty_voice::recording::id_of(path);
    let claim_path = commonty_voice::claims::claim_path(&file_id);
    let own = Own::new(device);
    let existing = own.get(&claim_path)?.and_then(|b| serde_json::from_slice::<commonty_voice::claims::Claim>(&b).ok());
    if commonty_voice::claims::decide(existing.as_ref(), id, now()) == commonty_voice::claims::Decision::Leave {
        return Err("Another of your devices is already on it".into());
    }
    own.put(&claim_path, &serde_json::to_vec(&commonty_voice::claims::Claim { file: file_id.clone(), device: id.to_string(), at: now() }).map_err(|e| e.to_string())?)?;
    let result = (|| {
        let (total, read) = in_pieces(device, path, MOST_FILE)?;
        if !still() {
            return Err("stopped".into());
        }
        let ext = path.rsplit_once('.').map_or("", |x| x.1);
        let pcm = decode(ext, total, read).ok_or("This computer cannot decode that file safely")?;
        let (_, settings, vocab) = api.current()?;
        let t = recorder(device)?.transcribe(&models_dir(device), &pcm, &settings, &vocab, still)?;
        // the transcript is derived from the recording, which stays: a file beside it, not a save
        let name = commonty_voice::transcript::transcript_name(path);
        device.with_client_lent(|c| {
            c.put(&name, t.vtt.as_bytes()).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })?;
        let e = commonty_voice::recording::entry(path, &file_id, &t, now());
        api.run(&json!({ "do": "put", "entry": e }))?;
        Ok(json!({ "name": name, "language": t.language }))
    })();
    // the claim is let go whichever way it ended
    let _ = own.remove(&claim_path);
    result
}

/// The account's rule for automatic transcription, run once behind Home after an
/// unlock: the first file it plans, if this device is a computer and the rule wants
/// any. A claim keeps another of the member's computers off the same file.
fn auto_pass(sitting: &Sitting, decode: Decode) {
    // long work only on a computer that is plugged in (or has no battery to run down)
    if cfg!(target_os = "android") || cfg!(target_os = "ios") || !commonty_voice::power::now().plugged_in() {
        return;
    }
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let own = Own::new(device);
    let api = Api { files: &own, now: now(), sure: sure(device), device: &id, mac: cfg!(target_os = "macos") };
    let Ok((account, _, _)) = api.current() else { return };
    let listing: Vec<(String, u64)> = device
        .with_client(|c| Ok(c.list().into_iter().filter(|l| !l.conflict).map(|l| (l.path.clone(), l.time)).collect()))
        .unwrap_or_default();
    let (media, existing) = commonty_voice::recording::from_listing(&listing);
    let claim_of = |file: &str| own.get(&commonty_voice::claims::claim_path(file)).ok().flatten().and_then(|b| serde_json::from_slice::<commonty_voice::claims::Claim>(&b).ok());
    let todo = commonty_voice::recording::plan(&account.recordings, &media, &existing, &claim_of, &id, now(), false);
    if let Some(m) = todo.first() {
        if let Err(e) = transcribe_file(device, &api, &id, &m.path, decode, &|| working(sitting)) {
            eprintln!("dictation: {}: {e}", m.path);
        }
    }
}

/// Movies' sound decoder, which the window hands over before the services are registered.
static DECODER: std::sync::OnceLock<Decode> = std::sync::OnceLock::new();

struct Dictation;

impl hooks::Service for Dictation {
    // nothing is held outside the device's memory: a lock ends the threads and drops the audio
    fn forget(&self, _: &Device, _ended: u64) {}

    fn after_unlock(&self, device: &Device) {
        if !on(device) {
            return end(device);
        }
        begin(device);
        if let Some(decode) = DECODER.get().copied() {
            device.behind(APP, move |sitting| auto_pass(sitting, decode));
        }
    }

    fn switched(&self, device: &Device) {
        #[cfg(not(target_os = "android"))]
        let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.turns += 1));
        if on(device) { begin(device) } else { end(device) }
    }
}

/// What Dictation does without being asked, begun at an unlock with it on, or when it is turned on: the shortcut, and
/// deleting what is not kept any longer
fn begin(device: &Device) {
    device.behind(APP, expire_daily);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    {
        x11::start_hotkey(device);
        wayland::start_hotkey(device);
    }
    #[cfg(target_os = "macos")]
    shortcut(device, mac::run);
    #[cfg(windows)]
    shortcut(device, windows::run);
    // a phone has no shortcut
    #[cfg(target_os = "android")]
    let _ = device;
}

/// Turned off: no shortcut, a recording under way thrown away with its audio, and the models let go
fn end(device: &Device) {
    let Ok(s) = sitting(device) else { return };
    let held = s.memory(|l: &mut Live| {
        l.pause.store(true, Ordering::Relaxed);
        l.hotkey_state.clear();
        // a shortcut the desktop holds is given back when its connection closes
        #[cfg(all(target_os = "linux", not(target_os = "android")))]
        let closers = std::mem::take(&mut l.closers);
        #[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
        let closers = ();
        (l.recorder.take(), closers)
    });
    if let Some((Some(rec), _)) = &held {
        rec.cancel();
    }
}

/// The decoder automatic transcription uses: given once, before `register`.
pub fn decode_with(decode: Decode) {
    let _ = DECODER.set(decode);
}

/// Brings the window forward; true: on the page that shows a text just taken from another app
type Front = Box<dyn Fn(bool) + Send + Sync>;
static FRONT: std::sync::OnceLock<Front> = std::sync::OnceLock::new();

/// The window hands this over, before the services are registered.
pub fn front_with(front: Front) {
    let _ = FRONT.set(front);
}

/// Dictation, told what the device does (commonty_app_device::hooks).
pub fn register() {
    hooks::register(APP, &Dictation);
}

#[cfg(all(test, unix))]
#[path = "kept_tests.rs"]
mod kept_tests;

impl DictationExt for Device {
    fn dictation_transcribe(&self, pcm: &[f32], still: &dyn Fn() -> bool) -> Result<commonty_voice::recording::Transcribed, String> {
        if !on(self) {
            return Err(OFF.into());
        }
        let id = device_id(self)?;
        let api = Api { files: &Own::new(self), now: now(), sure: sure(self), device: &id, mac: cfg!(target_os = "macos") };
        let (_, settings, vocab) = api.current()?;
        recorder(self)?.transcribe(&models_dir(self), pcm, &settings, &vocab, still)
    }

    fn dictation(&self, action: &Value, decode: Decode) -> Result<Value, String> {
        if !on(self) {
            return Err(OFF.into());
        }
        let id = device_id(self)?;
        let own = Own::new(self);
        let api = Api { files: &own, now: now(), sure: sure(self), device: &id, mac: cfg!(target_os = "macos") };
        match action["do"].as_str() {
            Some("models") => model_state(self),
            Some("pause") => model_pause(self),
            Some("download") => model_download(self, action["role"].as_str().and_then(role_of).ok_or("which model")?),
            Some("start") => {
                let kind = if action["mode"] == "meeting" { Kind::Meeting } else { Kind::Dictation };
                can_hear(self)?;
                begin_recording(self, &api, kind, api.current()?.1.microphone.as_deref())?;
                Ok(json!({ "recording": true }))
            }
            // spoken into a message of another app (AI, Monty)
            Some("talk") => {
                can_hear(self)?;
                let run = begin_recording(self, &api, Kind::Dictation, api.current()?.1.microphone.as_deref())?;
                sitting(self)?.memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now()))).ok_or(NOT_RECORDING)?;
                Ok(json!({ "run": run }))
            }
            Some("talked") => {
                let run = action["run"].as_u64().ok_or("which recording")?;
                if action["drop"] == true {
                    recorder(self)?.cancel_run(run);
                    return Ok(json!({ "ok": true }));
                }
                finish_recording(self, &api, &id, None, false, Take::Talk(run))
            }
            // its words were for another app's text, not for this window
            Some("stop") if recorder(self)?.run().is_some_and(|r| sitting(self).is_ok_and(|s| is_command(&s, r))) => {
                recorder(self)?.cancel();
                Ok(json!({ "text": "" }))
            }
            Some("stop") => match finish_recording(self, &api, &id, None, false, Take::Any)? {
                // begun by the shortcut there, and ended here, where nothing is typed
                v if v["secret"] == true => Err("That was said into a password field, so it is kept nowhere".into()),
                v => Ok(v),
            },
            Some("transcribe") => {
                let path = action["path"].as_str().ok_or("which recording")?;
                let s = sitting(self)?;
                transcribe_file(self, &api, &id, path, decode, &|| s.now())
            }
            Some("cancel") => {
                recorder(self)?.cancel();
                let _ = sitting(self)?.memory(|l: &mut Live| {
                    l.meeting = None;
                    l.kept_meetings.clear();
                });
                Ok(json!({ "ok": true }))
            }
            // the one that "Try again" would try. A meeting's notes stay, and are offered in the meetings list
            Some("dropKept") => {
                let (_, id) = recorder(self)?.end_kept().ok_or(NONE_KEPT)?;
                let _ = sitting(self)?.memory(|l: &mut Live| l.kept_meetings.retain(|k| k.0 != id));
                Ok(json!({ "ok": true }))
            }
            Some("note") => {
                let text = action["text"].as_str().unwrap_or("").trim().chars().take(2000).collect::<String>();
                let at = recorder(self)?.recording().filter(|r| r.0 == Kind::Meeting).map(|r| r.1).ok_or(NOT_RECORDING)?;
                let meeting = sitting(self)?.memory(|l: &mut Live| l.meeting.clone()).flatten().ok_or(NOT_RECORDING)?;
                if !text.is_empty() {
                    // kept as typed: a lock, a crash or a quit in the middle of a meeting loses none
                    let mut n = live_notes(&own, &meeting)?.unwrap_or(Notes { device: id.clone(), at: now(), notes: vec![] });
                    n.notes.push((at, text));
                    own.put(&live_path(&meeting), json!({ "device": n.device, "at": n.at, "notes": n.notes }).to_string().as_bytes())?;
                }
                Ok(json!({ "ok": true }))
            }
            // another try with the recording the engine could not recognise (kept in memory, nowhere else)
            Some("retry") => finish_recording(self, &api, &id, None, false, Take::Kept),
            // the meetings list offers the notes of a meeting that was never saved
            Some("library") if action["kinds"].as_array().is_some_and(|k| k.iter().any(|k| k == "meeting")) && ["folder", "query"].iter().all(|k| action[*k].as_str().unwrap_or("").trim().is_empty()) => {
                let mut answer = api.run(action)?;
                answer["left"] = left_over(self, &own, &id).iter().map(|(id, n)| json!({ "id": id, "at": n.at })).collect();
                Ok(answer)
            }
            Some("keepNotes") => keep_left_over(self, &api, &own, action["id"].as_str().ok_or("which notes")?),
            #[cfg(all(target_os = "linux", not(target_os = "android")))]
            Some("setShortcut") => set_shortcut(self, true, action["key"].as_str(), of_action(action)),
            #[cfg(all(target_os = "linux", not(target_os = "android")))]
            Some("dropShortcut") => set_shortcut(self, false, None, of_action(action)),
            Some("status") => {
                let kept = recorder(self).is_ok_and(|r| r.has_kept());
                let (state, notice, trigger, said, own_key, command, some) = sitting(self)?.memory(|l: &mut Live| (l.hotkey_state.clone(), l.notice.clone(), l.trigger.clone(), l.said, own_key(l), l.command_state.clone(), some_say(l))).unwrap_or_default();
                let notice = notice.filter(|(until, _)| now() < *until).map(|(_, m)| m);
                Ok(json!({ "hotkey": state, "notice": notice, "kept": kept, "trigger": trigger, "said": said, "own": own_key, "command": command,
                    // neither X nor a portal says which field has the keyboard, and what it is for
                    "secretUnknown": if some { json!("some") } else { json!(cfg!(all(target_os = "linux", not(target_os = "android")))) } }))
            }
            // no shortcut takes one there
            #[cfg(not(any(windows, target_os = "linux")))]
            Some("taken") => Ok(Value::Null),
            #[cfg(any(windows, target_os = "linux"))]
            Some(what @ ("taken" | "leaveTaken" | "armTaken" | "writeTaken" | "writeBack")) => {
                let s = sitting(self)?;
                let of = action["id"].as_u64().unwrap_or(0);
                match what {
                    "taken" => return Ok(command::taken(&s)),
                    "leaveTaken" => {
                        command::leave(&s, of);
                        return Ok(json!({}));
                    }
                    "armTaken" => return command::arm(&s, of, &action["then"]),
                    _ => {}
                }
                #[cfg(windows)]
                let there = windows::there(&s);
                #[cfg(not(windows))]
                let there = x11::there(&s);
                let mut there = there.ok_or("Nothing can be written into other apps here")?;
                let account = api.current()?.0;
                let done = if what == "writeBack" { command::write_back(&s, there.as_mut(), &account, of) } else { command::write(&s, there.as_mut(), &account, of, action["text"].as_str().unwrap_or("")) };
                // the page says why not, and the other app is in front by now
                if let (Err(_), Some(front)) = (&done, FRONT.get()) {
                    front(false);
                }
                done
            }
            Some("level") => {
                let r = recorder(self)?;
                let run = r.run();
                // only the page that began it, which names it, keeps it: the recorder's bar asks too, for any
                let mine = run.is_some() && action["run"].as_u64() == run;
                let talk = sitting(self)?.memory(|l: &mut Live| {
                    let t = l.talk.as_mut().filter(|t| Some(t.0) == run);
                    let is = t.is_some();
                    if let Some(t) = t.filter(|_| mine) {
                        t.1 = std::time::Instant::now();
                    }
                    is
                }).unwrap_or(false);
                Ok(json!({ "level": r.level(), "recording": r.recording().map(|x| x.1), "run": run, "talk": talk, "heard": r.heard() }))
            }
            Some(what @ ("correct" | "learnFrom")) => {
                let mut r = api.run(action)?;
                let unwanted = sitting(self)?.memory(|l: &mut Live| l.unwanted.clone()).unwrap_or_default();
                if let Some(ask) = r["ask"].as_array_mut() {
                    let some = !ask.is_empty();
                    ask.retain(|p| !unwanted.contains(&pair_of(p)));
                    if some && ask.is_empty() && what == "learnFrom" {
                        r["why"] = json!(commonty_voice::api::NOTHING_TO_LEARN);
                    }
                }
                Ok(r)
            }
            Some("dontLearn") => {
                // (locked meanwhile: there is nothing to keep it from)
                let _ = sitting(self)?.memory(|l: &mut Live| l.unwanted.insert(pair_of(action)));
                Ok(json!({ "ok": true }))
            }
            _ => api.run(action),
        }
    }
}
