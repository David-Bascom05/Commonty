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
use commonty_voice::api::{Api, Files};
use commonty_voice::models::{self, Role};
use commonty_voice_run::{Context, Finished, Kind, Recorder};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

mod helper;
#[cfg(not(target_os = "android"))]
mod host;
mod mic;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod wayland;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod x11;

pub(crate) const APP: &str = "dictation";
/// The answer to whoever asks while it is off
const OFF: &str = "Dictation is turned off (Settings, Apps)";
/// The notes a person types during a meeting, kept as they are typed
const LIVE_NOTES: &str = ".commonty/dictation/live/notes";
/// The most a file may be to be read whole for transcription.
const MOST_FILE: usize = 1 << 30;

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
    /// seconds of audio this computer recognised per second of work, as last measured serving a helper request
    speed: Option<f32>,
    /// open portal connections: dropped with the sitting, which ends what waits on them
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    closers: Vec<Box<dyn std::any::Any + Send>>,
    /// what the shortcut is doing, for Settings and the Record page: "on", or why it is not
    hotkey_state: String,
    /// what the desktop says the shortcut is, when it says (Wayland: the person may change it in its dialog)
    trigger: Option<String>,
    /// how often the app was turned on or off in this sitting (`shortcut`)
    #[cfg(not(target_os = "android"))]
    turns: u64,
    /// the other device the last recording went to, by name, and when
    heard_by: Option<(String, u64)>,
    /// the last thing that went wrong with a recording started by the shortcut, with when
    notice: Option<(u64, String)>,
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
}

impl Files for Own<'_> {
    fn get(&self, path: &str) -> Option<Vec<u8>> {
        self.saves.read(path).ok().flatten().map(|t| t.bytes)
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        // anywhere else it would show among the person's files, or be one of them
        if !path.starts_with(commonty_voice::settings::FOLDER) {
            return Err(format!("not Dictation's: {path}"));
        }
        // typed on what is there, so another device's text is kept beside, never overwritten
        let on = self.saves.read(path).ok().flatten().map(|t| t.stamp);
        self.saves.save_now(path, bytes, on).map(|_| ()).map_err(|e| e.to_string())
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        match self.saves.read(path).ok().flatten() {
            Some(t) => self.saves.remove(path, t.stamp).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    fn list(&self, prefix: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .device
            .with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with(prefix) && !l.conflict).map(|l| l.path.clone()).collect()))
            .unwrap_or_default();
        // what the boxes do not have yet
        out.extend(self.saves.waiting().into_iter().filter_map(|w| w.name).filter(|n| n.starts_with(prefix)));
        out.sort();
        out.dedup();
        out
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Ears => "ears",
        Role::Projector => "projector",
        Role::Whisper => "whisper",
        Role::Brain => "brain",
        Role::Voice => "voice",
        Role::Hearing => "hearing",
        Role::HearingDecoder => "hearing-decoder",
        Role::HearingJoiner => "hearing-joiner",
        Role::HearingTokens => "hearing-tokens",
    }
}

fn role_of(s: &str) -> Option<Role> {
    [Role::Ears, Role::Whisper, Role::Brain, Role::Voice, Role::Hearing].into_iter().find(|r| role_name(*r) == s)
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
    eprintln!("dictation: {message}");
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.notice = Some((now(), message))));
}

/// Says what the shortcut is doing (`Live::hotkey_state`); a phone has none
#[cfg(not(target_os = "android"))]
fn hotkey_state(device: &Device, state: &str) {
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.hotkey_state = state.to_string()));
}

/// Whether the person has Dictation on (Settings, Apps): nothing of it runs by itself, and it answers nobody, while it is off
fn on(device: &Device) -> bool {
    device.app_on(APP)
}

/// What runs behind the window goes on only while this holds: unlocked, and on
fn working(sitting: &Sitting) -> bool {
    sitting.now() && on(sitting.device())
}

/// Holds the shortcut with `run`, a system's own, once in a sitting, until the lock or until Dictation is turned off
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

/// Words while the person speaks: the streaming recogniser is loaded now (a dozen seconds, behind), where its files are here, so that
/// the first dictation has it. Called when Dictation begins and when its download is done.
fn prepare_hearing(device: &Device) {
    let Ok(rec) = recorder(device) else { return };
    if let Some(files) = Store::new(&models_dir(device)).ok().and_then(|st| models::hearing_ready(&st)) {
        rec.hear_with(files, None);
    }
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
                // words while the person speaks, where the streaming recogniser is downloaded (and its library is here)
                if let Some(files) = Store::new(&models_dir(&d)).ok().and_then(|st| models::hearing_ready(&st)) {
                    r.hear_with(files, None);
                }
                // another of the member's devices recognises a dictation this one cannot (no speech model here)
                r.use_helper(Arc::new(helper::Remote { device: d }));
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
    // Whisper is shown only where the person's language needs it: it is fetched when one of them is chosen, not before
    let own = Own::new(device);
    let id = device_id(device)?;
    let languages = Api { files: &own, now: now(), device: &id, mac: cfg!(target_os = "macos") }.current().1.languages;
    let wants_whisper = models::needs_whisper(&languages);
    let models: Vec<Value> = [Role::Ears, Role::Whisper, Role::Hearing, Role::Voice, Role::Brain].into_iter().filter(|r| *r != Role::Whisper || wants_whisper).map(|role| {
        // a role is one or more files (the speech model and its audio part): shown as one, sizes and bytes together
        let files = models::files(role);
        let first = &files[0];
        let size: u64 = files.iter().map(|w| w.file.size).sum();
        let ready = files.iter().all(|w| store.path(&w.file).is_some());
        let kept: u64 = if ready { size } else { files.iter().map(|w| if store.path(&w.file).is_some() { w.file.size } else { store.partial_len(&w.file) }).sum() };
        let active = busy.filter(|b| b.0 == role).map(|b| b.1);
        json!({
            "role": role_name(role), "name": first.name, "licence": first.licence, "size": size,
            "ready": ready,
            // the speech model is the one thing dictation cannot do without (Whisper, where the language needs it); the others make it better
            "required": role == Role::Ears || role == Role::Whisper,
            "note": match role { Role::Whisper => "for the language you chose, which Qwen3-ASR does not have", Role::Ears => "speech, in 30 languages and 22 Chinese dialects", Role::Voice => "finds where the speech is", Role::Hearing => "shows your words while you speak, and the sentence is final a moment after you stop", _ => "tidies what you said" },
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
            Ok(())
        });
        if let Err(e) = result {
            // a pause is not a failure
            if !paused.load(Ordering::Relaxed) {
                notice(sitting.device(), format!("The model could not be downloaded: {e}. What came is kept: press Download to carry on from there."));
            }
        }
        let _ = sitting.memory(|l: &mut Live| l.download = None);
        if role == Role::Hearing {
            prepare_hearing(sitting.device());
        }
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

/// The notes typed so far in this meeting: (seconds in, text)
fn live_notes(own: &Own) -> Vec<(f32, String)> {
    own.get(LIVE_NOTES).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// `as_heard`: no model touches the text (a session that cannot say which app has the keyboard)
fn stop_recording(device: &Device, api: &Api, id: &str, app: Option<&str>, as_heard: bool) -> Result<Value, String> {
    finish_recording(device, api, id, app, as_heard, false)
}

/// `retry`: the recording the engine did not answer for is recognised again, instead of a new one stopped
fn finish_recording(device: &Device, api: &Api, id: &str, app: Option<&str>, as_heard: bool, retry: bool) -> Result<Value, String> {
    let (mut account, settings, vocab) = api.current();
    if as_heard {
        account.clean_up = false;
    }
    let title = format!("Meeting {}", commonty_voice::history::year_month(now()).1);
    let own = Own::new(device);
    let notes = live_notes(&own);
    let _ = sitting(device)?.memory(|l: &mut Live| l.heard_by = None);
    let ctx = Context { account: &account, device: &settings, vocab: &vocab, device_name: id, app, id: &new_id(id), title: &title, now: now(), notes: &notes };
    let rec = recorder(device)?;
    let done = if retry { rec.retry(&models_dir(device), &ctx)? } else { rec.stop(&models_dir(device), &ctx)? };
    let _ = own.remove(LIVE_NOTES);
    match done {
        Finished::Dictation(d) => {
            if let Some(r) = &d.record {
                api.keep_dictation(r)?;
            }
            // the text goes out now; the clean-up model, if it has something to do, runs behind it and what it makes of the text
            // replaces it in history only. It is never typed over what is on the screen: the person may have written on.
            if let (Some(t), Some(r)) = (d.tidy.clone(), d.record.clone()) {
                let rec = recorder(device)?;
                let dir = models_dir(device);
                let id = id.to_string();
                let (settings, vocab) = (settings.clone(), vocab.clone());
                device.behind(APP, move |sitting| {
                    // the heavier recogniser hears the sound again (kept in memory until now, zeroed by it), then the clean-up model: only
                    // what history keeps is replaced, never what was typed
                    let better = rec.second_look(&dir, &settings, &vocab).and_then(|b| rec.second_text(&dir, &t, &b));
                    let Some(cleaned) = better.or_else(|| rec.tidy(&dir, &t)) else { return };
                    if !working(sitting) {
                        return;
                    }
                    let device = sitting.device();
                    let own = Own::new(device);
                    let api = Api { files: &own, now: now(), device: &id, mac: cfg!(target_os = "macos") };
                    let _ = api.keep_dictation(&commonty_voice::history::Record { text: cleaned, ..r });
                });
            }
            Ok(json!({ "text": d.outcome.text, "raw": d.outcome.raw, "lang": d.lang, "heardBy": heard_by(device) }))
        }
        Finished::Meeting(m) => {
            let e = api.keep_meeting(&m)?;
            Ok(json!({ "text": e.text, "entry": e.id }))
        }
    }
}

/// The other device the last recording went to, as the window is told
fn heard_by(device: &Device) -> Value {
    let by = sitting(device).ok().and_then(|s| s.memory(|l: &mut Live| l.heard_by.clone())).flatten();
    by.map_or(Value::Null, |(name, at)| json!({ "name": name, "at": at }))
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
    let existing = own.get(&claim_path).and_then(|b| serde_json::from_slice::<commonty_voice::claims::Claim>(&b).ok());
    if commonty_voice::claims::decide(existing.as_ref(), id, now()) == commonty_voice::claims::Decision::Leave {
        return Err("Another of your devices is already on it".into());
    }
    own.put(&claim_path, &serde_json::to_vec(&commonty_voice::claims::Claim { file: file_id.clone(), device: id.to_string(), at: now() }).map_err(|e| e.to_string())?)?;
    let result = (|| {
        let bytes = device.with_client(|c| c.get(path).map_err(|e| e.to_string()))?;
        if bytes.len() > MOST_FILE {
            return Err("That file is too large to transcribe here".to_string());
        }
        let total = bytes.len() as u64;
        let held = Arc::new(bytes);
        let read: Read = Arc::new(move |at, len| {
            let start = usize::try_from(at).map_err(|_| "past what is held".to_string())?;
            let end = start.saturating_add(len as usize).min(held.len());
            if start >= end {
                return Err("past what is held".into());
            }
            Ok(held[start..end].to_vec())
        });
        if !still() {
            return Err("stopped".into());
        }
        let ext = path.rsplit_once('.').map_or("", |x| x.1);
        let pcm = decode(ext, total, read).ok_or("This computer cannot decode that file safely")?;
        let (_, settings, vocab) = api.current();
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
    let api = Api { files: &own, now: now(), device: &id, mac: cfg!(target_os = "macos") };
    let (account, _, _) = api.current();
    let listing: Vec<(String, u64)> = device
        .with_client(|c| Ok(c.list().into_iter().filter(|l| !l.conflict).map(|l| (l.path.clone(), l.time)).collect()))
        .unwrap_or_default();
    let (media, existing) = commonty_voice::recording::from_listing(&listing);
    let claim_of = |file: &str| own.get(&commonty_voice::claims::claim_path(file)).and_then(|b| serde_json::from_slice::<commonty_voice::claims::Claim>(&b).ok());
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

/// What Dictation does without being asked, begun at an unlock with it on, or when it is turned on: helping the
/// member's other devices, the recogniser for the words while speaking, and the shortcut
fn begin(device: &Device) {
    helper::begin(device);
    prepare_hearing(device);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    {
        x11::start_hotkey(device);
        wayland::start_hotkey(device);
    }
    #[cfg(target_os = "macos")]
    shortcut(device, mac::run);
    #[cfg(windows)]
    shortcut(device, windows::run);
}

/// Turned off: no helper, no shortcut, a recording under way thrown away with its audio, and the models let go
fn end(device: &Device) {
    helper::end(device);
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

/// Dictation, told what the device does (commonty_app_device::hooks).
pub fn register() {
    helper::register_protocol();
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
        let api = Api { files: &Own::new(self), now: now(), device: &id, mac: cfg!(target_os = "macos") };
        let (_, settings, vocab) = api.current();
        recorder(self)?.transcribe(&models_dir(self), pcm, &settings, &vocab, still)
    }

    fn dictation(&self, action: &Value, decode: Decode) -> Result<Value, String> {
        if !on(self) {
            return Err(OFF.into());
        }
        let id = device_id(self)?;
        let own = Own::new(self);
        let api = Api { files: &own, now: now(), device: &id, mac: cfg!(target_os = "macos") };
        match action["do"].as_str() {
            Some("models") => model_state(self),
            Some("pause") => model_pause(self),
            Some("download") => model_download(self, action["role"].as_str().and_then(role_of).ok_or("which model")?),
            Some("start") => {
                let kind = if action["mode"] == "meeting" { Kind::Meeting } else { Kind::Dictation };
                // nothing is recorded for another device before the person said yes to that, once
                if let (Kind::Dictation, Some(name)) = (kind, helper::unasked(self)) {
                    return Ok(json!({ "recording": false, "askOthers": name }));
                }
                let _ = own.remove(LIVE_NOTES);
                let (_, settings, vocab) = api.current();
                let rec = recorder(self)?;
                // what to expect, for the words shown while the person speaks
                rec.hint(settings.languages.clone(), vocab.context(400));
                rec.start(kind, settings.microphone.as_deref())?;
                Ok(json!({ "recording": true }))
            }
            Some("stop") => stop_recording(self, &api, &id, None, false),
            // whether another of the member's devices may hear what this one cannot recognise
            Some("others") => {
                let d = commonty_voice::settings::Device { others: Some(action["on"].as_bool().ok_or("yes or no")?), ..api.current().1 };
                api.run(&json!({ "do": "setDevice", "device": d }))
            }
            Some("setDevice") => {
                let done = api.run(action)?;
                // helping may have been turned on or off: the member's other devices are told
                self.behind(APP, |sitting| helper::publish(sitting.device()));
                Ok(done)
            }
            Some("transcribe") => {
                let path = action["path"].as_str().ok_or("which recording")?;
                let s = sitting(self)?;
                transcribe_file(self, &api, &id, path, decode, &|| s.now())
            }
            Some("cancel") => {
                recorder(self)?.cancel();
                Ok(json!({ "ok": true }))
            }
            Some("note") => {
                let text = action["text"].as_str().unwrap_or("").trim().chars().take(2000).collect::<String>();
                let at = recorder(self)?.recording().map(|r| r.1).ok_or("Not recording")?;
                if !text.is_empty() {
                    // kept as typed: a lock, a crash or a quit in the middle of a meeting loses none
                    let mut notes = live_notes(&own);
                    notes.push((at, text));
                    own.put(LIVE_NOTES, &serde_json::to_vec(&notes).map_err(|e| e.to_string())?)?;
                }
                Ok(json!({ "ok": true }))
            }
            // another try with the recording the engine did not answer for (kept in memory, nowhere else)
            Some("retry") => finish_recording(self, &api, &id, None, false, true),
            Some("status") => {
                let kept = recorder(self).is_ok_and(|r| r.has_kept());
                let (state, notice, trigger) = sitting(self)?.memory(|l: &mut Live| (l.hotkey_state.clone(), l.notice.clone(), l.trigger.clone())).unwrap_or_default();
                // a notice is shown for a minute, then it is old news
                let notice = notice.filter(|(at, _)| now().saturating_sub(*at) < 60).map(|(_, m)| m);
                Ok(json!({ "hotkey": state, "notice": notice, "kept": kept, "trigger": trigger, "heardBy": heard_by(self) }))
            }
            Some("level") => {
                let r = recorder(self)?;
                Ok(json!({ "level": r.level(), "recording": r.recording().map(|x| x.1), "heard": r.heard(), "heardBy": heard_by(self) }))
            }
            _ => api.run(action),
        }
    }
}
