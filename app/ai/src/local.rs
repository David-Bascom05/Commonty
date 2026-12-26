//! This device's own model (docs/design/ai.md, Models): which one suits it,
//! its download, and answering with it. Linux first; elsewhere there is none
//! yet, and the page offers a provider's.
#[cfg(target_os = "linux")]
pub use here::*;
#[cfg(not(target_os = "linux"))]
pub use nowhere::*;

/// The app started with this is the engine's process
pub const ENGINE_FLAG: &str = "--ai-engine";

#[cfg(target_os = "linux")]
mod here {
    use crate::{held, tell, Begun, APP};
    use commonty_ai::attest::Proof;
    use commonty_ai::engine::Ran;
    use commonty_ai::provenance::ModelRef;
    use commonty_ai::route::{Candidate, Route};
    use commonty_ai::runtime::backend::{Done, Event, Flow, Job, Limits, Message};
    use commonty_ai::runtime::fetch::{Fetch, Https, Stoppable};
    use commonty_ai::runtime::store::{self, Store};
    use commonty_ai_device::models::{self, Hardware, Model};
    use commonty_ai_device::worker::{self, Turn, Worker};
    use commonty_app_device::device::Device;
    use serde_json::{json, Value};
    use std::io;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    /// The model let go when nothing was asked for this long: its memory is the computer's again
    const IDLE: Duration = Duration::from_secs(600);

    /// Left free on the disk beside a model: what the app saves goes there too
    const SPARE: u64 = 500_000_000;
    const GB: u64 = 1_000_000_000;

    /// The download being made
    struct Getting {
        id: &'static str,
        stop: Arc<AtomicBool>,
        /// what came of it goes when it has ended
        removed: bool,
    }

    /// The engine and the download. Of the person's, only the engine's process holds
    /// anything (a chat's words), and `end` ends it
    struct Local {
        worker: Worker,
        hardware: OnceLock<Hardware>,
        looking: AtomicBool,
        getting: Mutex<Option<Getting>>,
        /// the download asked for, gone on with after a lock
        wanted: Mutex<Option<&'static str>>,
        /// which use was the last
        used: AtomicU64,
        /// the draft being read, and its end asked for
        reading: Mutex<Option<Arc<AtomicBool>>>,
        /// the newest sitting that used the engine or began a download
        sitting: Mutex<Begun>,
    }

    fn local() -> &'static Local {
        static L: OnceLock<Local> = OnceLock::new();
        L.get_or_init(|| Local {
            worker: Worker::new(worker::this_program()),
            hardware: OnceLock::new(),
            looking: AtomicBool::new(false),
            getting: Mutex::new(None),
            wanted: Mutex::new(None),
            used: AtomicU64::new(0),
            reading: Mutex::new(None),
            sitting: Mutex::default(),
        })
    }

    pub fn engine_process() -> i32 {
        worker::serve()
    }

    fn store(d: &Device) -> Result<Store, String> {
        Store::new(&d.dir.join("models")).map_err(|e| e.to_string())
    }

    /// The bytes the disk lacks for the rest of `m`, rounded up to what is said of
    /// them; 0: there is room, or it cannot be told
    fn missing(s: &Store, dir: &Path, m: &Model) -> u64 {
        let rest = m.file.size - s.partial_len(&m.file);
        if rest == 0 || s.path(&m.file).is_some() {
            return 0;
        }
        let lacking = commonty_storage::boxes::disk_space(dir).map_or(0, |(free, _)| (rest + SPARE).saturating_sub(free));
        lacking.next_multiple_of(if lacking < GB { GB / 1000 } else { GB / 10 })
    }

    fn lacks(missing: u64) -> String {
        if missing < GB {
            return format!("{} MB more free space is needed", missing / (GB / 1000));
        }
        format!("{}.{} GB more free space is needed", missing / GB, missing % GB / (GB / 10))
    }

    /// The model's bytes from its address, until `stop`
    struct Source {
        https: Https,
        stop: Arc<AtomicBool>,
    }

    impl Fetch for Source {
        fn open(&self, url: &str, from: u64) -> io::Result<Box<dyn io::Read + Send>> {
            if self.stop.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let inner = self.https.open(url, from).map_err(|e| io::Error::other(format!("The download did not start: {e}")))?;
            Ok(Box::new(Stoppable { inner, stop: self.stop.clone() }))
        }
    }

    /// The best model that is here whole
    fn ready(d: &Device) -> Option<Model> {
        let s = store(d).ok()?;
        models::all().into_iter().find(|m| s.path(&m.file).is_some())
    }

    pub fn candidates(d: &Device) -> Vec<Candidate> {
        ready(d)
            .map(|m| Candidate { route: Route::Device, name: String::new(), model: m.id.into(), rank: m.rank, good: true, wait: 1.0, speed: 15.0, proof: Proof::Own })
            .into_iter()
            .collect()
    }

    /// What the page shows of it. The hardware is looked at behind the window, once, and the page told
    pub fn state(d: &Device) -> Value {
        let l = local();
        if l.hardware.get().is_none() && !l.looking.swap(true, Ordering::SeqCst) {
            let began = d.behind(APP, |s| {
                match using(s.device()).and_then(|t| t.hardware()) {
                    Ok(h) => drop(local().hardware.set(h)),
                    // asked again when the page is next drawn
                    Err(e) => eprintln!("AI: this computer's graphics card: {e}"),
                }
                local().looking.store(false, Ordering::SeqCst);
                tell(&json!({ "local": true }));
            });
            if !began {
                l.looking.store(false, Ordering::SeqCst);
            }
        }
        let hw = l.hardware.get();
        let s = store(d).ok();
        let view = |m: &Model| {
            let ready = s.as_ref().is_some_and(|s| s.path(&m.file).is_some());
            let got = if ready { m.file.size } else { s.as_ref().map_or(0, |s| s.partial_len(&m.file)) };
            let missing = s.as_ref().map_or(0, |s| missing(s, &d.dir.join("models"), m));
            json!({ "id": m.id, "name": m.name, "licence": m.licence, "size": m.file.size, "got": got, "ready": ready, "missing": missing })
        };
        json!({
            "offered": true,
            "looked": hw.is_some(),
            "gpu": hw.and_then(|h| h.gpu.as_ref()).map(|g| g.0.clone()),
            // (by the memory alone, so the first page knows it at once)
            "suits": models::suits(&hw.cloned().unwrap_or_else(|| Hardware { gpu: None, ram: models::ram() })).map(|m| m.id),
            "models": models::all().iter().map(view).collect::<Vec<_>>(),
            "getting": held(&l.getting).is_some().then(|| *held(&l.wanted)),
        })
    }

    pub fn get(d: &Device, id: &str) -> Result<Value, String> {
        let m = models::by_id(id).ok_or("not a model Commonty offers")?;
        let lack = missing(&store(d)?, &d.dir.join("models"), &m);
        if lack > 0 {
            return Err(lacks(lack));
        }
        using(d)?;
        let l = local();
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut g = held(&l.getting);
            if g.is_some() {
                return Ok(json!({ "ok": true }));
            }
            *g = Some(Getting { id: m.id, stop: stop.clone(), removed: false });
            *held(&l.wanted) = Some(m.id);
        }
        let mine = stop;
        let began = d.behind(APP, move |s| {
            let size = m.file.size;
            let mut told = Instant::now();
            let done = store(s.device()).and_then(|store| {
                let source = Source { https: Https::default(), stop: mine.clone() };
                let come = store.fetch(&m.file, &source, &mut |n| {
                    if told.elapsed() > Duration::from_millis(250) {
                        told = Instant::now();
                        tell(&json!({ "download": { "id": m.id, "got": n, "size": size } }));
                    }
                });
                come.map_err(|e| match e {
                    // something else filled the disk meanwhile
                    store::Error::Io(e) if e.kind() == io::ErrorKind::StorageFull => lacks(missing(&store, &s.device().dir.join("models"), &m).max(GB / 1000)),
                    e => e.to_string(),
                })
            });
            let stopped = mine.load(Ordering::SeqCst);
            if !stopped {
                *held(&local().wanted) = None;
            }
            {
                // held until it is gone: a new download of it waits
                let mut g = held(&local().getting);
                if g.take().is_some_and(|g| g.removed) {
                    if let Err(e) = store(s.device()).and_then(|store| store.remove(&m.file.sha256).map_err(|e| e.to_string())) {
                        eprintln!("AI: a download removed: {e}");
                    }
                }
            }
            tell(&json!({ "local": true, "error": done.err().filter(|_| !stopped) }));
            if !stopped && s.now() {
                let _ = warm(s.device());
            }
        });
        if !began {
            *held(&l.getting) = None;
            return Err("Commonty is locked".into());
        }
        Ok(json!({ "ok": true }))
    }

    /// What came is kept, and `get` goes on from it
    pub fn pause() -> Result<Value, String> {
        *held(&local().wanted) = None;
        stop_getting();
        Ok(json!({ "ok": true }))
    }

    fn stop_getting() {
        if let Some(s) = held(&local().getting).as_ref() {
            s.stop.store(true, Ordering::SeqCst);
        }
    }

    /// The model, or what came of a download that is paused
    pub fn remove(d: &Device, id: &str) -> Result<Value, String> {
        let m = models::by_id(id).ok_or("not a model Commonty offers")?;
        let l = local();
        {
            let mut g = held(&l.getting);
            let mut wanted = held(&l.wanted);
            if *wanted == Some(m.id) {
                *wanted = None;
            }
            if let Some(g) = g.as_mut().filter(|g| g.id == m.id) {
                g.stop.store(true, Ordering::SeqCst);
                g.removed = true;
                return Ok(json!({ "ok": true }));
            }
        }
        // only a whole one is in the engine: another may be answering
        if store(d)?.path(&m.file).is_some() {
            l.worker.end();
        }
        store(d)?.remove(&m.file.sha256).map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true }))
    }

    /// Said before anything of this sitting's is begun here: its turn at the
    /// engine, over with the sitting
    fn using(d: &Device) -> Result<Turn<'static>, String> {
        // the lock first: `end` holds it while it ends the one before
        let mut last = held(&local().sitting);
        *last = Begun::now(d)?;
        Ok(local().worker.turn())
    }

    fn load(d: &Device, m: &Model) -> Result<Turn<'static>, String> {
        let sitting = d.sitting();
        let turn = using(d)?;
        let path = store(d)?.checked(&m.file).map_err(|e| e.to_string())?;
        // checking takes a while: none is started for a sitting that is over
        if d.sitting() != sitting {
            return Err("locked".into());
        }
        // a card it was not chosen for may still hold it: tried, and the processor if not
        let loaded = turn.load(&m.file.sha256, &path, true);
        if d.sitting() != sitting {
            return Err("locked".into());
        }
        loaded.map(|_| turn)
    }

    /// The model loaded before the first question, behind the window
    pub fn warm(d: &Device) -> Result<Value, String> {
        if let Some(m) = ready(d) {
            d.behind(APP, move |s| {
                if let Err(e) = load(s.device(), &m) {
                    eprintln!("AI: {e}");
                }
                idle(s.device());
            });
        }
        Ok(json!({ "ok": true }))
    }

    /// Ends the engine if nothing else is asked of it for a while
    fn idle(d: &Device) {
        let mine = local().used.fetch_add(1, Ordering::SeqCst) + 1;
        d.behind(APP, move |s| {
            let until = Instant::now() + IDLE;
            while s.now() && Instant::now() < until {
                std::thread::sleep(Duration::from_secs(1));
                if local().used.load(Ordering::SeqCst) != mine {
                    return;
                }
            }
            if s.now() {
                local().worker.end();
            }
        });
    }

    pub fn run(d: &Device, id: &str, job: &Job, remember: bool, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
        let m = models::by_id(id).ok_or("that model is not on this device")?;
        // an answer goes first, and on from what is read
        stop_reading();
        // in use from here: the idle clock starts again when it is done
        local().used.fetch_add(1, Ordering::SeqCst);
        let turn = load(d, &m)?;
        let mut job = job.clone();
        if let Job::Generate { limits, slot, .. } = &mut job {
            *slot = remember.then_some(0);
            limits.temperature = limits.temperature.or(Some(m.temperature));
            limits.top_p = limits.top_p.or(Some(m.top_p));
        }
        let done = turn.run(&job, out);
        idle(d);
        Ok((done?, Ran { model: Some(ModelRef { id: m.id.into(), quant: m.file.quant.clone(), sha256: m.file.sha256.clone() }), ..Default::default() }))
    }

    /// The conversation of a message still being typed, read into the model before it is sent: its answer goes on
    /// from there. One at a time, and an answer goes first. `told`: how much of it is read; None, it is over
    pub fn read(d: &Device, messages: Vec<Message>, limits: Limits, told: impl Fn(Option<(u32, u32)>) + Send + 'static) -> Result<Value, String> {
        let m = ready(d).ok_or("no model is on this device")?;
        let mine = Arc::new(AtomicBool::new(false));
        if let Some(before) = held(&local().reading).replace(mine.clone()) {
            before.store(true, Ordering::SeqCst);
        }
        let began = d.behind(APP, move |s| {
            let d = s.device();
            let on = || s.now() && !mine.load(Ordering::SeqCst);
            local().used.fetch_add(1, Ordering::SeqCst);
            let read = if on() { load(d, &m) } else { Err("over".into()) }.and_then(|turn| {
                turn.run(&Job::Read { messages, limits }, &mut |e| {
                    if !on() {
                        return Flow::Stop;
                    }
                    if let Event::Reading { read, all } = e {
                        told(Some((read, all)));
                    }
                    Flow::Go
                })
            });
            // a text too long for the model is said when it is sent
            if let Err(e) = read.as_ref().map(drop).map_err(|e| e.as_str()).or_else(|e| if on() { Err(e) } else { Ok(()) }) {
                eprintln!("AI: a draft was not read ahead: {e}");
            }
            // another may have taken its place, and speaks for itself
            if held(&local().reading).take_if(|r| Arc::ptr_eq(r, &mine)).is_some() {
                told(None);
            }
            idle(d);
        });
        if !began {
            stop_reading();
            return Err("Commonty is locked".into());
        }
        Ok(json!({ "ok": true }))
    }

    /// What is read by then stays with the model
    pub fn stop_reading() {
        if let Some(r) = held(&local().reading).as_ref() {
            r.store(true, Ordering::SeqCst);
        }
    }

    /// At a lock of the sitting `ended`: the engine ends with the words in it, and a download pauses
    pub fn end(d: &Device, ended: u64) {
        // held to the end: what a newer sitting begins waits, and is not the one ended
        let last = held(&local().sitting);
        if !last.over(d, ended) {
            return;
        }
        stop_getting();
        stop_reading();
        local().worker.end();
    }

    pub fn go_on(d: &Device) {
        let wanted = *held(&local().wanted);
        if let Some(id) = wanted {
            // the one before it ends within a read
            for _ in 0..100 {
                if held(&local().getting).is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = get(d, id);
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod nowhere {
    use commonty_ai::engine::Ran;
    use commonty_ai::route::Candidate;
    use commonty_ai::runtime::backend::{Done, Event, Flow, Job, Limits, Message};
    use commonty_app_device::device::Device;
    use serde_json::{json, Value};

    const NONE: &str = "models on this device come to Linux first";

    pub fn engine_process() -> i32 {
        2
    }
    pub fn candidates(_: &Device) -> Vec<Candidate> {
        vec![]
    }
    pub fn state(_: &Device) -> Value {
        json!({ "offered": false, "looked": true, "models": [] })
    }
    pub fn get(_: &Device, _: &str) -> Result<Value, String> {
        Err(NONE.into())
    }
    pub fn pause() -> Result<Value, String> {
        Err(NONE.into())
    }
    pub fn remove(_: &Device, _: &str) -> Result<Value, String> {
        Err(NONE.into())
    }
    pub fn warm(_: &Device) -> Result<Value, String> {
        Ok(json!({ "ok": true }))
    }
    pub fn run(_: &Device, _: &str, _: &Job, _: bool, _: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
        Err(NONE.into())
    }
    pub fn read(_: &Device, _: Vec<Message>, _: Limits, _: impl Fn(Option<(u32, u32)>) + Send + 'static) -> Result<Value, String> {
        Err(NONE.into())
    }
    pub fn stop_reading() {}
    pub fn end(_: &Device, _: u64) {}
    pub fn go_on(_: &Device) {}
}
