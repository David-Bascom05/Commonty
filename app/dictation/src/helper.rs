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
use commonty_transport::{Conn, NodeAddr, Transport};
use commonty_voice::helper;
use commonty_voice_net::{Helper, Power, Request};
use commonty_voice_run::Engines;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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

/// The speech model as the member's other devices use it, in a process of its own beside the one this device hears its own member
/// with. It stays for `READY` after the last request, so that the next dictation need not wait for it to load; a lock and `end` let it go.
pub(crate) struct Helping {
    pub(crate) engines: Engines,
    /// one request at a time, so that the one given up is the one that runs
    pub(crate) lane: Mutex<()>,
    pub(crate) used: Mutex<Instant>,
}

const READY: Duration = Duration::from_secs(120);

/// What one connection asks of it
struct Ears {
    device: Device,
    /// its request runs now, and it was given up
    runs: AtomicBool,
    given_up: AtomicBool,
}

impl Ears {
    fn get(&self) -> Result<Arc<Helping>, BackendError> {
        let gone = |e: String| BackendError::Engine(e);
        let dir = models_dir(&self.device);
        sitting(&self.device)
            .map_err(gone)?
            .memory(|l: &mut Live| {
                if !on(&self.device) {
                    return Err(OFF.to_string());
                }
                if l.helping.is_none() {
                    let engines = Engines::supervised(&dir, false, super::worker_command())?;
                    l.helping = Some(Arc::new(Helping { engines, lane: Mutex::new(()), used: Mutex::new(Instant::now()) }));
                }
                Ok(l.helping.as_ref().expect("just set").clone())
            })
            .unwrap_or_else(|| Err("locked".into()))
            .map_err(gone)
    }

    fn there(&self) -> Option<Arc<Helping>> {
        sitting(&self.device).ok()?.memory(|l: &mut Live| l.helping.clone())?
    }
}

impl Backend for Ears {
    fn describe(&self) -> Described {
        Described { engine: "ggml".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        self.given_up.store(false, Ordering::SeqCst);
        let h = self.get()?;
        let _lane = h.lane.lock().unwrap_or_else(|e| e.into_inner());
        self.runs.store(true, Ordering::SeqCst);
        // given up while it waited for its turn
        if self.given_up.load(Ordering::SeqCst) {
            self.runs.store(false, Ordering::SeqCst);
            return Ok(Done { usage: Default::default(), finish: Finish::Stopped });
        }
        let started = Instant::now();
        let done = h.engines.ears.run(job, out);
        self.runs.store(false, Ordering::SeqCst);
        *h.used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        let done = done?;
        // how fast this computer recognised: what the asking devices rank helpers by. A few words say little of it
        if let Job::Transcribe { pcm, .. } = job {
            let heard = pcm.len() as f32 / 16_000.0;
            let speed = heard / started.elapsed().as_secs_f32().max(0.001);
            if heard > 3.0 && done.finish != Finish::Stopped && speed.is_finite() {
                let _ = sitting(&self.device).map(|s| s.memory(|l: &mut Live| l.speed = Some(speed)));
            }
        }
        Ok(done)
    }
    fn hurry(&self) {
        self.given_up.store(true, Ordering::SeqCst);
        if self.runs.load(Ordering::SeqCst) {
            if let Some(h) = self.there() {
                h.engines.ears.hurry();
            }
        }
    }
    fn clear(&self, slot: u32) -> Result<(), BackendError> {
        self.there().map_or(Ok(()), |h| h.engines.ears.clear(slot))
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
    let ears = Arc::new(Ears { device: device.clone(), runs: AtomicBool::new(false), given_up: AtomicBool::new(false) });
    let helper = Arc::new(Helper {
        enabled: Arc::new(move || g1.enabled()),
        backend: ears.clone(),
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
        // it is over: the model keeps nothing of what it heard, and goes when nobody asks again soon
        let over = tokio::task::spawn_blocking(move || {
            let _ = ears.clear(0);
            publish(&ears.device);
        });
        let _ = over.await;
        tokio::time::sleep(READY).await;
        let idle = tokio::task::spawn_blocking(move || {
            sitting(&watched).ok()?.memory(|l: &mut Live| l.helping.take_if(|h| h.used.lock().unwrap_or_else(|e| e.into_inner()).elapsed() >= READY))
        });
        drop(idle.await);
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

/// Recognition on another of the member's devices, as the recorder's engine when this device has no speech model.
pub struct Remote {
    device: Device,
    way: Way,
    /// the connection of this dictation, and whose it is
    held: Mutex<Option<([u8; 32], Conn)>>,
    given_up: tokio::sync::Notify,
}

/// The way to another of the member's devices, while it is one: none for any other
type Way = Box<dyn Fn(&Device, &[u8; 32]) -> Option<(NodeAddr, Arc<dyn Transport>, tokio::runtime::Handle)> + Send + Sync>;

impl Remote {
    pub fn new(device: Device) -> Remote {
        Remote::by(device, Box::new(|d, key| d.net.own_dial(key)))
    }

    pub(crate) fn by(device: Device, way: Way) -> Remote {
        Remote { device, way, held: Mutex::new(None), given_up: tokio::sync::Notify::new() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<([u8; 32], Conn)>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks the device this dictation already goes to, or the right computer first and the next when one refuses or is gone.
    /// Nothing is sent unless the person allowed it, and the device that hears it is named to them. None: given up (`hurry`).
    pub fn ask(&self, pcm: &[f32], languages: &[String], vocabulary: &[String]) -> Result<Option<(String, Option<String>)>, String> {
        let device = &self.device;
        if others(device) != Some(true) {
            return Err("none of your other devices may hear what this one records (Dictation settings)".into());
        }
        let mut last = "none of your other devices is a helper right now".to_string();
        let held = self.held().as_ref().map(|h| h.0);
        for key in held.into_iter().chain(helpers(device)) {
            // trusted at this moment too, a moment before anything goes out
            let Some((addr, transport, rt)) = (self.way)(device, &key) else {
                self.close();
                continue;
            };
            let r = Request { languages: languages.to_vec(), vocabulary: vocabulary.to_vec(), model: ears_sha(), pcm, wait: None };
            let before = heard(device);
            let asked = async {
                let open = self.held().as_ref().filter(|h| h.0 == key).map(|h| h.1.clone());
                let conn = match open {
                    Some(c) => c,
                    None => {
                        let c = commonty_voice_net::dial(transport.as_ref(), &addr).await?;
                        *self.held() = Some((key, c.clone()));
                        c
                    }
                };
                // said from the moment sound goes out, not once an answer came
                hears(device, &name_of(device, &key));
                commonty_voice_net::ask_over(&conn, r).await
            };
            let answer = rt.block_on(async {
                tokio::select! {
                    a = asked => Some(a),
                    // the request is let go of, which the helper takes for what it is
                    () = self.given_up.notified() => None,
                }
            });
            match answer {
                None => return Ok(None),
                Some(Ok(answer)) => return Ok(Some(answer)),
                Some(Err(e)) => {
                    self.close();
                    // one that refuses reads none of it
                    if matches!(e, commonty_voice_net::Error::Refused(_)) {
                        let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.heard_by = before));
                    }
                    last = e.to_string();
                }
            }
        }
        Err(last)
    }

    fn close(&self) {
        if let Some((_, c)) = self.held().take() {
            c.close("done");
        }
    }
}

/// The devices that heard the recording that goes on, or the last one, by name, and when
fn heard(device: &Device) -> Option<(String, u64)> {
    sitting(device).ok()?.memory(|l: &mut Live| l.heard_by.clone())?
}

pub(crate) fn hears(device: &Device, name: &str) {
    let names = match heard(device) {
        Some((all, _)) if all == name || all.ends_with(&format!(" and {name}")) => all,
        // the first one went away while the person spoke
        Some((all, _)) => format!("{all} and {name}"),
        None => name.to_string(),
    };
    let _ = sitting(device).map(|s| s.memory(|l: &mut Live| l.heard_by = Some((names, now()))));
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
        let answer = std::thread::scope(|s| s.spawn(|| self.ask(pcm, languages, context)).join())
            .map_err(|_| BackendError::Engine("the helper's answer was lost".into()))?
            .map_err(BackendError::Engine)?;
        let Some((text, lang)) = answer else { return Ok(Done { usage: Default::default(), finish: Finish::Stopped }) };
        let _ = out(Event::Segment { start: 0.0, end: pcm.len() as f32 / 16_000.0, text, lang });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn hurry(&self) {
        // nobody waiting: nothing to give up, and nothing is remembered for the next request
        self.given_up.notify_waiters();
    }
    /// The dictation is over
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        self.close();
        Ok(())
    }
}
