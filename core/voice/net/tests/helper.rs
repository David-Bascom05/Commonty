//! A helper and an asking device over the in-memory transport: the helper's
//! refusals come before any audio is read or any model runs.
use commonty_ai_runtime::backend::{Backend, Event, Scripted};
use commonty_transport::mem::Hub;
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use commonty_voice::helper::ALPN;
use commonty_voice_net::{ask, Error, Helper, Power, Request};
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
}

fn power(b: Option<u8>, charging: bool, busy: bool) -> Power {
    Power { battery: b, charging, own_dictation: busy }
}

/// the helper (key 1), the member's phone (key 2) and a stranger's computer (key 3), all known to the records
async fn rig(texts: Vec<Vec<Event>>) -> (Rig, Arc<dyn Transport>) {
    let hub = Hub::new();
    let roster = Roster::new();
    for (n, who, owner) in [(1u8, "computer", "me"), (2, "phone", "me"), (3, "stranger", "other")] {
        roster.set(key(n), peer(who, owner));
    }
    let helper_t: Arc<dyn Transport> = hub.node(key(1), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let asker: Arc<dyn Transport> = hub.node(key(2), roster.clone(), vec![ALPN.as_bytes().to_vec()]);
    let stranger: Arc<dyn Transport> = hub.node(key(3), roster, vec![ALPN.as_bytes().to_vec()]);
    let backend = Arc::new(Scripted::answering(texts));
    let own = Arc::new(Mutex::new(power(Some(90), false, false)));
    let devices = Arc::new(Mutex::new(vec![key(1).hex(), key(2).hex()]));
    let (o, d) = (own.clone(), devices.clone());
    let h = Arc::new(Helper {
        backend: backend.clone() as Arc<dyn Backend>,
        devices: Arc::new(move || d.lock().unwrap().clone()),
        power: Arc::new(move || { let p = o.lock().unwrap(); Power { battery: p.battery, charging: p.charging, own_dictation: p.own_dictation } }),
    });
    tokio::spawn(h.serve(helper_t.clone()));
    let addr = helper_t.addr();
    (Rig { asker, helper_addr: addr, backend, own, devices }, stranger)
}

fn seg(t: &str) -> Vec<Event> {
    vec![Event::Segment { start: 0.0, end: 1.0, text: t.into(), lang: Some("en".into()) }]
}

fn req(pcm: &[f32]) -> Request<'_> {
    Request { languages: vec!["en".into()], vocabulary: vec!["Commonty".into()], model: "m1".into(), pcm }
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
        commonty_ai_runtime::backend::Job::Transcribe { pcm: got, languages, context } => {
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
