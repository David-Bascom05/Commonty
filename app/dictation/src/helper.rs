//! A computer as a helper for the member's own devices, and asking one
//! (docs/design/dictation.md, Helpers). The device layer trusts the account's own devices on
//! `commonty/ai/1` and hands their connections here (`commonty_app_device::own`); this module
//! decides what is served: only while the one switch in Settings is on, never on a phone, only
//! while this computer has charge to spare and is not dictating itself. The helper writes
//! nothing and zeroes what it heard; the audio goes straight between the two devices, sealed
//! by the transport.
use super::*;
use commonty_ai_runtime::backend::{Backend, Described, Done, Error as BackendError, Event, Finish, Flow, Job, LoadSpec};
use commonty_app_device::own::announce;
use commonty_transport::Conn;
use commonty_voice::helper;
use commonty_voice_net::{Helper, Power, Request};
use commonty_voice_run::Engines;
use std::path::Path;
use std::sync::Mutex;

/// At the app's start: the transport is told to bind `commonty/ai/1`, so the member's own devices can reach it.
pub fn register_protocol() {
    announce(helper::ALPN.as_bytes());
}

/// At each unlock: connections of the member's own devices on it come here, until the lock drops the handler.
pub fn unlocked(device: &Device) {
    let d = device.clone();
    device.net.protocols().serve(helper::ALPN.as_bytes(), Arc::new(move |conn| take(&d, conn)));
}

/// The speech model of this device, loaded when the first request needs it.
struct Ears {
    dir: PathBuf,
    engines: Mutex<Option<Arc<Engines>>>,
}

impl Ears {
    fn get(&self) -> Result<Arc<Engines>, BackendError> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            *e = Some(Arc::new(Engines::from_store(&self.dir, false).map_err(BackendError::Engine)?));
        }
        Ok(e.as_ref().expect("just set").clone())
    }
}

impl Backend for Ears {
    fn describe(&self) -> Described {
        Described { engine: "ggml".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {
        *self.engines.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        self.get()?.ears.run(job, out)
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}

/// What the helper protocol asks of this device at each request.
struct Gate {
    device: Device,
}

impl Gate {
    fn api<'a>(&self, own: &'a Own, id: &'a str) -> Api<'a> {
        Api { files: own, now: now(), device: id, phone: cfg!(target_os = "android"), mac: cfg!(target_os = "macos") }
    }

    fn enabled(&self) -> bool {
        let Ok(id) = device_id(&self.device) else { return false };
        let own = Own::new(&self.device);
        let switch = self.api(&own, &id).current().1.helper;
        helper::serves(cfg!(target_os = "android") || cfg!(target_os = "ios"), switch)
    }

    fn power(&self) -> Power {
        let p = commonty_voice::power::now();
        let dictating = sitting(&self.device)
            .ok()
            .and_then(|s| s.memory(|l: &mut Live| l.recorder.as_ref().is_some_and(|r| r.recording().is_some())))
            .unwrap_or(false);
        Power { battery: p.battery, charging: p.charging, own_dictation: dictating }
    }
}

/// A connection of an own device on `commonty/ai/1`, from the transport's runtime.
fn take(device: &Device, conn: Conn) {
    let device = device.clone();
    let (g1, g2, g3) = (Arc::new(Gate { device: device.clone() }), Arc::new(Gate { device: device.clone() }), device.clone());
    let helper = Arc::new(Helper {
        enabled: Arc::new(move || g1.enabled()),
        backend: Arc::new(Ears { dir: models_dir(&device), engines: Mutex::new(None) }),
        // the account's list as the newest check of its log names it, asked again at each request
        devices: Arc::new(move || g3.net.own().hex()),
        power: Arc::new(move || g2.power()),
    });
    tokio::spawn(async move { helper.handle(conn).await });
}

/// Asks the member's own devices, in turn, to recognise `pcm`; the first that answers wins.
/// Any refusal or failure goes on to the next, and with none left the asker finishes alone.
pub fn ask(device: &Device, pcm: &[f32], languages: Vec<String>, vocabulary: Vec<String>, model: &str) -> Result<(String, Option<String>), String> {
    let mut last = "none of your other devices is a helper right now".to_string();
    for key in device.net.own().list() {
        let Some((addr, transport, rt)) = device.net.own_dial(&key) else { continue };
        let r = Request { languages: languages.clone(), vocabulary: vocabulary.clone(), model: model.into(), pcm };
        match rt.block_on(async { commonty_voice_net::ask(transport.as_ref(), &addr, r).await }) {
            Ok(answer) => return Ok(answer),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// Recognition on another of the member's devices, as a backend for one dictation: what the
/// recorder falls back on when this device has no speech model.
pub struct Remote {
    pub device: Device,
}

impl Backend for Remote {
    fn describe(&self) -> Described {
        Described { engine: "helper".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        let Job::Transcribe { pcm, languages, context } = job else { return Err(BackendError::Unsupported("anything but recognition")) };
        // the transport's runtime is waited on from a thread of no runtime
        let seconds = pcm.len() as f32 / 16_000.0;
        let (text, lang) = std::thread::scope(|s| {
            s.spawn(|| ask(&self.device, pcm, languages.clone(), context.clone(), "speech")).join()
        })
        .map_err(|_| BackendError::Engine("the helper's answer was lost".into()))?
        .map_err(BackendError::Engine)?;
        let _ = out(Event::Segment { start: 0.0, end: seconds, text, lang });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}
