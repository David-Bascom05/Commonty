//! A helper and an asking device over the in-memory transport: the helper's
//! refusals come before any audio is read or any model runs.
use commonty_ai_runtime::backend::{Backend, Event, Scripted};
use commonty_transport::mem::Hub;
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use commonty_voice::helper::ALPN;
use commonty_voice_net::{ask, ask_over, wipe, Error, Helper, Power, Request};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn key(n: u8) -> NodeKey {
    NodeKey([n; 32])
}

fn peer(name: &str, owner: &str) -> Peer {
    Peer { kind: Kind::Device, name: name.into(), owner: owner.into() }
}

struct Rig {
    asker: Arc<dyn Transport>,
    helper_addr: NodeAddr,
    backend: Arc<Scripted>,
    own: Arc<Mutex<Power>>,
    devices: Arc<Mutex<Vec<String>>>,
    enabled: Arc<AtomicBool>,
    bad: Arc<dyn Transport>,
}

fn power(b: Option<u8>, charging: bool, busy: bool) -> Power {
    Power { battery: b, charging, own_dictation: busy }
}

/// the helper (key 1), the member's phone (key 2) and a stranger's computer (key 3), all known to the records
type State = Box<dyn Fn() -> String + Send + Sync>;
static STATES: Mutex<Vec<(String, State)>> = Mutex::new(Vec::new());

async fn rig(texts: Vec<Vec<Event>>) -> (Rig, Arc<dyn Transport>) {
    // every wait of the helper path is bounded here, and one that does not end prints where it is stuck
    // and what every rig of this process holds (devices, switch, power, what the model was asked)
    commonty_voice_net::set_step(std::time::Duration::from_secs(10));
    // COMMONTY_JITTER_US=<most pause> COMMONTY_JITTER_SEED=<n>: pauses of up to that long around every wait, to look for a race
    if let Some(us) = std::env::var("COMMONTY_JITTER_US").ok().and_then(|v| v.parse::<u64>().ok()) {
        let seed = std::env::var("COMMONTY_JITTER_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        commonty_voice_net::set_jitter(std::time::Duration::from_micros(us), seed);
    }
    commonty_voice_net::set_dump_hook(|| {
        STATES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(n, f)| format!("  [{n}] {}\n", f())).collect()
    });
    let hub = Hub::new();
    let roster = Roster::new();
    for (n, who, owner) in [(1u8, "computer", "me"), (2, "phone", "me"), (3, "stranger", "other")] {
        roster.set(key(n), peer(who, owner));
    }
    // a box the records know, which a helper must never serve even if its key were on the account's list
    roster.set(key(4), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    let helper_t: Arc<dyn Transport> = hub.node(key(1), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let asker: Arc<dyn Transport> = hub.node(key(2), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let stranger: Arc<dyn Transport> = hub.node(key(3), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let a_box: Arc<dyn Transport> = hub.node(key(4), roster, vec![ALPN.as_bytes().to_vec()]);
    let backend = Arc::new(Scripted::answering(texts));
    let own = Arc::new(Mutex::new(power(Some(90), false, false)));
    let devices = Arc::new(Mutex::new(vec![key(1).hex(), key(2).hex(), key(4).hex()]));
    let enabled = Arc::new(AtomicBool::new(true));
    let en = enabled.clone();
    let (o, d) = (own.clone(), devices.clone());
    let h = Arc::new(Helper {
        enabled: Arc::new(move || en.load(Ordering::SeqCst)),
        backend: backend.clone() as Arc<dyn Backend>,
        devices: Arc::new(move || d.lock().unwrap().clone()),
        power: Arc::new(move || { let p = o.lock().unwrap(); Power { battery: p.battery, charging: p.charging, own_dictation: p.own_dictation } }),
        gate_within: None,
    });
    {
        let (d, en, o, b) = (devices.clone(), enabled.clone(), own.clone(), backend.clone());
        let name = std::thread::current().name().unwrap_or("?").to_string();
        STATES.lock().unwrap_or_else(|e| e.into_inner()).push((name, Box::new(move || {
            let p = o.lock().map(|p| (p.battery, p.charging, p.own_dictation)).ok();
            format!("devices {} enabled {} power {:?} asked {}", d.lock().map(|d| d.len()).unwrap_or(99), en.load(Ordering::SeqCst), p, b.asked.lock().map(|a| a.len()).unwrap_or(99))
        })));
    }
    tokio::spawn(h.serve(helper_t.clone()));
    let addr = helper_t.addr();
    (Rig { asker, helper_addr: addr, backend, own, devices, enabled, bad: a_box }, stranger)
}

fn seg(t: &str) -> Vec<Event> {
    vec![Event::Segment { start: 0.0, end: 1.0, text: t.into(), lang: Some("en".into()) }]
}

fn req(pcm: &[f32]) -> Request<'_> {
    Request { languages: vec!["en".into()], vocabulary: vec!["Commonty".into()], model: "m1".into(), pcm, wait: None }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_own_device_is_helped_and_the_helper_runs_only_that() {
    let (r, _) = rig(vec![seg("hello from the helper")]).await;
    let pcm: Vec<f32> = (0..16_000 * 3).map(|i| (i as f32 / 50.0).sin() * 0.3).collect();
    let (text, lang) = ask(r.asker.as_ref(), &r.helper_addr, req(&pcm)).await.unwrap();
    assert_eq!((text.as_str(), lang.as_deref()), ("hello from the helper", Some("en")));
    let asked = r.backend.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    match &asked[0] {
        commonty_ai_runtime::backend::Job::Transcribe { pcm: got, languages, context, .. } => {
            assert_eq!(got.len(), pcm.len());
            assert!(got.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-3));
            assert_eq!((languages.as_slice(), context.as_slice()), (&["en".to_string()][..], &["Commonty".to_string()][..]));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_or_a_removed_device_is_closed_and_no_model_runs() {
    let (r, stranger) = rig(vec![seg("secret")]).await;
    // another member's device: in the signed records, not one of this member's own
    let e = ask(stranger.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.expect_err("refused");
    assert!(matches!(e, Error::Net(_) | Error::Protocol(_)), "{e}");
    // the phone, once the newest link no longer lists it
    r.devices.lock().unwrap().retain(|d| *d != key(2).hex());
    assert!(ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.is_err());
    assert!(r.backend.asked.lock().unwrap().is_empty(), "the audio path never ran");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_or_low_helper_says_so_to_its_own_device() {
    let (r, _) = rig(vec![seg("x"), seg("y")]).await;
    *r.own.lock().unwrap() = power(Some(10), false, false);
    let e = ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.err().unwrap();
    assert!(matches!(&e, Error::Refused(w) if w.contains("Battery")), "{e}");
    *r.own.lock().unwrap() = power(Some(10), true, false);
    assert_eq!(ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.unwrap().0, "x");
    *r.own.lock().unwrap() = power(Some(90), false, true);
    let e = ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.err().unwrap();
    assert!(matches!(&e, Error::Refused(w) if w.contains("Busy")), "{e}");
    assert_eq!(r.backend.asked.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn more_audio_than_a_dictation_can_be_is_refused_before_the_model() {
    let (r, _) = rig(vec![seg("never")]).await;
    let too_long = vec![0.0f32; 16_000 * (commonty_voice::helper::MOST_SECONDS + 5)];
    let e = ask(r.asker.as_ref(), &r.helper_addr, req(&too_long)).await.err().unwrap();
    assert!(matches!(e, Error::Refused(_) | Error::Net(_) | Error::Protocol(_)), "{e}");
    assert!(r.backend.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_helper_means_the_asker_finishes_alone() {
    let (r, _) = rig(vec![]).await;
    // nothing at that key: unreachable, so the caller falls back to its own engine
    let nowhere = NodeAddr::new(key(9));
    let local_ran = AtomicBool::new(false);
    let r1 = ask(r.asker.as_ref(), &nowhere, req(&[0.1; 1600])).await;
    let text = match r1 {
        Ok((t, _)) => t,
        Err(_) => { local_ran.store(true, Ordering::SeqCst); "finished on this device".to_string() }
    };
    assert!(local_ran.load(Ordering::SeqCst));
    assert_eq!(text, "finished on this device");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_box_is_never_served_even_if_its_key_were_on_the_list() {
    let (r, _) = rig(vec![seg("never")]).await;
    assert!(ask(r.bad.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.is_err());
    assert!(r.backend.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_taken_off_the_list_is_refused_at_once_on_a_connection_it_already_holds() {
    let (r, _) = rig(vec![seg("first"), seg("second")]).await;
    let conn = r.asker.dial(&r.helper_addr, ALPN.as_bytes()).await.unwrap();
    let (text, _) = ask_over(&conn, req(&[0.1; 1600])).await.unwrap();
    assert_eq!(text, "first");
    // the account's list changes: the phone is removed
    r.devices.lock().unwrap().retain(|d| *d != key(2).hex());
    assert!(ask_over(&conn, req(&[0.1; 1600])).await.is_err(), "the next request is refused");
    assert_eq!(r.backend.asked.lock().unwrap().len(), 1, "and the audio never reached a model");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_switch_in_settings_turns_helping_off_and_on_at_the_next_request() {
    let (r, _) = rig(vec![seg("one"), seg("two")]).await;
    r.enabled.store(false, Ordering::SeqCst);
    let e = ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.err().unwrap();
    assert!(matches!(&e, Error::Refused(w) if w.contains("Off")), "{e}");
    assert!(r.backend.asked.lock().unwrap().is_empty());
    r.enabled.store(true, Ordering::SeqCst);
    assert_eq!(ask(r.asker.as_ref(), &r.helper_addr, req(&[0.1; 1600])).await.unwrap().0, "one");
}

#[test]
fn what_was_heard_is_zeroed_whether_or_not_the_job_ran() {
    let mut job = commonty_ai_runtime::backend::Job::Transcribe { pcm: vec![0.5; 1000], languages: vec![], context: vec![], so_far: false, tell: false };
    wipe(&mut job);
    match job {
        commonty_ai_runtime::backend::Job::Transcribe { pcm, .. } => assert!(pcm.iter().all(|s| *s == 0.0)),
        _ => unreachable!(),
    }
}

/// A helper that takes the connection and the audio and never says a word.
#[tokio::test(flavor = "multi_thread")]
async fn a_helper_that_never_answers_is_given_up_within_the_time_the_audio_allows() {
    let (r, _) = rig(vec![]).await;
    let hub_silent = commonty_transport::mem::Hub::new();
    let roster = Roster::new();
    roster.set(key(1), peer("computer", "me"));
    roster.set(key(2), peer("phone", "me"));
    let silent: Arc<dyn Transport> = hub_silent.node(key(1), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let asker: Arc<dyn Transport> = hub_silent.node(key(2), roster, vec![ALPN.as_bytes().to_vec()]);
    let held = Arc::new(Mutex::new(Vec::new()));
    let h = held.clone();
    let s2 = silent.clone();
    tokio::spawn(async move {
        while let Some(conn) = s2.accept().await {
            // kept open, read from, never answered
            let h = h.clone();
            tokio::spawn(async move {
                while let Ok(mut s) = conn.accept().await {
                    let mut sink = Vec::new();
                    let _ = tokio::io::AsyncReadExt::read_to_end(&mut s.recv, &mut sink).await;
                    h.lock().unwrap().push(s);
                }
            });
        }
    });
    let t = std::time::Instant::now();
    let mut request = req(&[0.1; 1600]);
    request.wait = Some(std::time::Duration::from_millis(150));
    let e = ask(asker.as_ref(), &silent.addr(), request).await.expect_err("no answer");
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    assert!(e.to_string().contains("timed out"), "{e}");
    drop(r);
}

/// The device the helper belongs to may be busy with a lock of its own when it is asked who may use it: the helper
/// must say it is busy, and go on serving the others, not stop the transport's threads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_will_not_say_who_may_use_it_makes_the_helper_busy_and_stops_nothing_else() {
    let hub = Hub::new();
    let roster = Roster::new();
    for (n, who) in [(1u8, "computer"), (2, "phone")] {
        roster.set(key(n), peer(who, "me"));
    }
    let helper_t: Arc<dyn Transport> = hub.node(key(1), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let asker: Arc<dyn Transport> = hub.node(key(2), roster, vec![ALPN.as_bytes().to_vec()]);
    let stuck = Arc::new(AtomicBool::new(true));
    // let go when the test ends, however it ends: a closure that never returns would hold the runtime's end for ever
    struct Release(Arc<AtomicBool>);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _release = Release(stuck.clone());
    let st = stuck.clone();
    let backend = Arc::new(Scripted::answering(vec![seg("hello")]));
    let h = Arc::new(Helper {
        enabled: Arc::new(|| true),
        backend: backend.clone() as Arc<dyn Backend>,
        // the device's lock is held by something else: this does not return until it is let go
        devices: Arc::new(move || {
            while st.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            vec![key(2).hex()]
        }),
        power: Arc::new(|| power(Some(90), true, false)),
        gate_within: Some(std::time::Duration::from_millis(300)),
    });
    tokio::spawn(h.serve(helper_t.clone()));
    let t = std::time::Instant::now();
    let e = ask(asker.as_ref(), &helper_t.addr(), req(&[0.1; 1600])).await.expect_err("busy");
    assert!(matches!(&e, Error::Refused(w) if w.contains("Busy")), "{e}");
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    // the transport's own two threads were free all along: a task on the runtime runs at once, and when the device lets
    // go the next request is served
    let ran = tokio::time::timeout(std::time::Duration::from_secs(1), tokio::spawn(async { 1 + 1 })).await;
    assert!(ran.is_ok());
    stuck.store(false, Ordering::SeqCst);
    assert_eq!(ask(asker.as_ref(), &helper_t.addr(), req(&[0.1; 1600])).await.unwrap().0, "hello");
}
