//! A computer as a helper for the member's own devices, and asking one
//! (docs/design/dictation.md, Helpers). The device layer trusts the account's own devices on
//! `commonty/ai/1` and hands their connections here (`commonty_app_device::own`); this module
//! decides what is served: only while Dictation is on and the person turned helping on in its
//! settings, never on a phone, only while this computer has charge to spare and is not dictating itself. The helper writes
//! nothing and zeroes what it heard; the audio goes straight between the two devices, sealed
//! by the transport. This device sends what it heard to another only when the person allowed it
//! (`settings::Device::others`, asked once before the first time), and says which device it was.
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

/// Connections of the member's own devices on it come here, until the lock or `end` drops the handler.
pub fn begin(device: &Device) {
    let d = device.clone();
    device.net.protocols().serve(helper::ALPN.as_bytes(), Arc::new(move |conn| take(&d, conn)));
    // whether this device is a helper is told to the member's others, now and after each request it serves
    device.behind(APP, |sitting| publish(sitting.device()));
}

/// Dictation is off: nobody is served, and no record says otherwise. A request under way ends by itself (`take`).
pub fn end(device: &Device) {
    device.net.protocols().end(helper::ALPN.as_bytes());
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
/// last; removed when Dictation or helping is off, on a phone, or the model is not here. Other devices read it
/// to ask the right computer first. It holds no audio and no text.
pub fn publish(device: &Device) {
    offer(device, Store::new(&models_dir(device)).is_ok_and(|s| commonty_voice::models::ears_ready(&s).is_some()));
}

/// `have`: the speech model is on this device, whole
pub(crate) fn offer(device: &Device, have: bool) {
    let Ok(key) = device.with_client(|c| Ok(hex::encode(c.device_key().public()))) else { return };
    let own = Own::new(device);
    let gate = Gate { device: device.clone() };
    let record = commonty_voice::helper::Helper { device: key, reach: String::new(), models: vec![ears_sha()], speed: sitting(device).ok().and_then(|s| s.memory(|l: &mut Live| l.speed)).flatten().unwrap_or(1.0), at: now() };
    let Some(path) = record.path() else { return };
    if gate.enabled() && have {
        let _ = own.put(&path, &serde_json::to_vec(&record).unwrap_or_default());
    }
    // looked at after the writing too: turned off meanwhile, no record stays
    if !(have && gate.enabled()) {
        let _ = own.remove(&path);
    }
}

/// What the helper protocol asks of this device at each request.
struct Gate {
    device: Device,
}

impl Gate {
    fn api<'a>(&self, own: &'a Own, id: &'a str) -> Api<'a> {
        Api { files: own, now: now(), device: id, mac: cfg!(target_os = "macos") }
    }

    fn enabled(&self) -> bool {
        let Ok(id) = device_id(&self.device) else { return false };
        let own = Own::new(&self.device);
        let switch = on(&self.device) && self.api(&own, &id).current().1.helper;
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
pub(crate) fn take(device: &Device, conn: Conn) {
    let device = device.clone();
    let (g1, g2, g3, g4) = (Arc::new(Gate { device: device.clone() }), Arc::new(Gate { device: device.clone() }), device.clone(), device.clone());
    let helper = Arc::new(Helper {
        enabled: Arc::new(move || g1.enabled()),
        backend: Arc::new(Ears { device: Some(device.clone()), dir: models_dir(&device), engines: Mutex::new(None) }),
        // the account's list as the newest check of its log names it, asked again at each request
        devices: Arc::new(move || g3.net.own().hex()),
        power: Arc::new(move || g2.power()),
        gate_within: None,
    });
    let watched = g4;
    tokio::spawn(async move {
        // turned off while it serves: the connection is dropped, which closes it, and no answer goes out
        let off = async {
            // off already: the protocol refuses it, and says why
            if !on(&watched) {
                return std::future::pending().await;
            }
            while watched.this_sitting().is_some() && on(&watched) {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        };
        tokio::select! {
            () = helper.handle(conn) => {}
            () = off => {}
        }
    });
}

/// The member's devices that say they are helpers (their records), the right one first: the fastest that holds
/// the speech model. A record is believed only for a device that is trusted now.
fn helpers(device: &Device) -> Vec<[u8; 32]> {
    let own = Own::new(device);
    let records: Vec<commonty_voice::helper::Helper> = own
        .list(commonty_voice::helper::DIR)
        .iter()
        .filter_map(|p| own.get(p))
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    let me = device.with_client(|c| Ok(hex::encode(c.device_key().public()))).unwrap_or_default();
    commonty_voice::helper::order(&records, &me, &ears_sha(), now())
        .into_iter()
        .filter_map(|h| hex::decode(&h.device).ok().and_then(|k| <[u8; 32]>::try_from(k).ok()))
        .filter(|k| device.net.own().has(k))
        .collect()
}

/// What the person calls that device
fn name_of(device: &Device, key: &[u8; 32]) -> String {
    let named = device.with_client(|c| Ok(c.account().devices().iter().find(|m| m.sign == *key).map(|m| m.name.clone())));
    named.ok().flatten().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "another of your devices".into())
}

fn others(device: &Device) -> Option<bool> {
    let id = device_id(device).ok()?;
    let own = Own::new(device);
    Gate { device: device.clone() }.api(&own, &id).current().1.others
}

/// The device a dictation would go to, when the person was never asked whether it may: this one has no speech
/// model and another of theirs offers one.
pub fn unasked(device: &Device) -> Option<String> {
    let here = Store::new(&models_dir(device)).is_ok_and(|s| commonty_voice::models::files(Role::Ears).iter().all(|w| s.path(&w.file).is_some()));
    if here || others(device).is_some() {
        return None;
    }
    helpers(device).first().map(|k| name_of(device, k))
}

/// Whether one of the member's other devices offers to hear this one, and may
pub fn ready(device: &Device) -> bool {
    others(device) == Some(true) && !helpers(device).is_empty()
}

/// Asks the right computer first, and the next when one refuses or is gone; with none left the asker finishes on
/// itself. Nothing is sent unless the person allowed it, and the device that hears it is named to them.
pub fn ask(device: &Device, pcm: &[f32], languages: Vec<String>, vocabulary: Vec<String>, model: &str) -> Result<(String, Option<String>), String> {
    if others(device) != Some(true) {
        return Err("none of your other devices may hear what this one records (Dictation settings)".into());
    }
    let say = |by: Option<String>| {
        let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.heard_by = by.map(|n| (n, now()))));
    };
    let mut last = "none of your other devices is a helper right now".to_string();
    for key in helpers(device) {
        // trusted at this moment too, a moment before the dial
        let Some((addr, transport, rt)) = device.net.own_dial(&key) else { continue };
        let r = Request { languages: languages.clone(), vocabulary: vocabulary.clone(), model: model.into(), pcm, wait: None };
        let answer = rt.block_on(async {
            let conn = commonty_voice_net::dial(transport.as_ref(), &addr).await?;
            // said from the moment sound goes out, not once an answer came
            say(Some(name_of(device, &key)));
            let answer = commonty_voice_net::ask_over(&conn, r).await;
            conn.close("done");
            answer
        });
        match answer {
            Ok(answer) => return Ok(answer),
            Err(e) => {
                // one that refuses reads none of it
                if matches!(e, commonty_voice_net::Error::Refused(_)) {
                    say(None);
                }
                last = e.to_string();
            }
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
