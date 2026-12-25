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
    // whether this device is a helper is told to the member's others, now and after each request it serves
    device.behind(APP, |sitting| publish(sitting.device()));
}

/// The speech model of this device, loaded when the first request needs it.
struct Ears {
    device: Option<Device>,
    dir: PathBuf,
    engines: Mutex<Option<Arc<Engines>>>,
}

impl Ears {
    fn get(&self) -> Result<Arc<Engines>, BackendError> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            *e = Some(Arc::new(Engines::supervised(&self.dir, false, super::worker_command()).map_err(BackendError::Engine)?));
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
        let started = std::time::Instant::now();
        let done = self.get()?.ears.run(job, out)?;
        // how fast this computer recognised: what the asking devices rank helpers by
        if let (Job::Transcribe { pcm, .. }, Some(d)) = (job, self.device.as_ref()) {
            let took = started.elapsed().as_secs_f32().max(0.001);
            let speed = (pcm.len() as f32 / 16_000.0) / took;
            if speed.is_finite() && speed > 0.0 {
                let _ = sitting(d).map(|s| s.memory(|l: &mut Live| l.speed = Some(speed)));
                publish(d);
            }
        }
        Ok(done)
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}

fn ears_sha() -> String {
    commonty_voice::models::wanted(commonty_voice::models::Role::Ears).file.sha256
}

/// Says whether this device is a helper (docs/design/dictation.md, Offloading): a small record in
/// the member's own space naming its key, the speech model it holds and how fast it recognised
/// last; removed when helping is off, on a phone, or the model is not here. Other devices read it
/// to ask the right computer first. It holds no audio and no text.
pub fn publish(device: &Device) {
    let Ok(id) = device_id(device) else { return };
    let Ok(key) = device.with_client(|c| Ok(hex::encode(c.device_key().public()))) else { return };
    let own = Own::new(device);
    let gate = Gate { device: device.clone() };
    let record = commonty_voice::helper::Helper { device: key, reach: String::new(), models: vec![ears_sha()], speed: sitting(device).ok().and_then(|s| s.memory(|l: &mut Live| l.speed)).flatten().unwrap_or(1.0), at: now() };
    let Some(path) = record.path() else { return };
    let have = Store::new(&models_dir(device)).ok().is_some_and(|s| commonty_voice::models::ready(&s, commonty_voice::models::Role::Ears).is_some());
    let _ = id;
    if gate.enabled() && have {
        let _ = own.put(&path, &serde_json::to_vec(&record).unwrap_or_default());
    } else {
        let _ = own.remove(&path);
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
        backend: Arc::new(Ears { device: Some(device.clone()), dir: models_dir(&device), engines: Mutex::new(None) }),
        // the account's list as the newest check of its log names it, asked again at each request
        devices: Arc::new(move || g3.net.own().hex()),
        power: Arc::new(move || g2.power()),
        gate_within: None,
    });
    tokio::spawn(async move { helper.handle(conn).await });
}

/// Asks the right computer first: the helpers the member's devices say they are (their records),
/// the fastest that holds the speech model first; the next when one refuses or is gone; with none
/// left the asker finishes on itself. A device with no record is not a helper and is not asked.
pub fn ask(device: &Device, pcm: &[f32], languages: Vec<String>, vocabulary: Vec<String>, model: &str) -> Result<(String, Option<String>), String> {
    let own = Own::new(device);
    let records: Vec<commonty_voice::helper::Helper> = own
        .list(commonty_voice::helper::DIR)
        .iter()
        .filter_map(|p| own.get(p))
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    let me = device.with_client(|c| Ok(hex::encode(c.device_key().public()))).unwrap_or_default();
    let mut last = "none of your other devices is a helper right now".to_string();
    for h in commonty_voice::helper::order(&records, &me, &ears_sha(), now()) {
        let Some(key) = hex::decode(&h.device).ok().and_then(|k| <[u8; 32]>::try_from(k).ok()) else { continue };
        // a record is believed only for a device the account's list names now
        let Some((addr, transport, rt)) = device.net.own_dial(&key) else { continue };
        let r = Request { languages: languages.clone(), vocabulary: vocabulary.clone(), model: model.into(), pcm, wait: None };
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
            s.spawn(|| ask(&self.device, pcm, languages.clone(), context.clone(), &ears_sha())).join()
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
