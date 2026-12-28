//! The person's own boxes (docs/design/ai.md, A box of your own): which of
//! them answer, their model's download, and an answer by one. A box is asked
//! only when the account's own sealed records say it is this person's
//! (`Device::my_boxes`), and it answers only its owner's devices.
use crate::{tell, AiDevice, APP};
use commonty_ai::attest::Proof;
use commonty_ai::engine::Ran;
use commonty_ai::provenance::ModelRef;
use commonty_ai::route::{Candidate, Route};
use commonty_ai::runtime::backend::{Done, Event, Finish, Flow, Job, Usage};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage_net::ai::ALPN;
use commonty_transport::{NodeAddr, Transport};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DIAL: Duration = Duration::from_secs(15);
/// The box gives a sign of life every 2 s
const SILENT: Duration = Duration::from_secs(30);
/// The boxes are looked at again when the page asks and this has passed
const OLD: Duration = Duration::from_secs(30);
const MOST_LINE: usize = 1 << 20;

/// One of the person's boxes, as it last answered
#[derive(Clone, Debug, PartialEq)]
struct Mine {
    id: String,
    name: String,
    /// `{"type":"state"}` of core/ai/box, files.rs; none: it did not answer
    said: Option<Value>,
}

impl Mine {
    fn ready(&self) -> Option<&str> {
        let m = &self.said.as_ref()?["model"];
        (m["ready"] == true).then(|| m["id"].as_str())?
    }

    /// Turned on by the owner; one that did not answer is not known to be
    fn on(&self) -> bool {
        self.said.as_ref().is_some_and(|v| v["on"] != false)
    }
}

/// What is known of them this sitting
#[derive(Default)]
struct Known {
    boxes: Vec<Mine>,
    looked: Option<Instant>,
    following: bool,
}
impl OfSitting for Known {
    const APP: &'static str = APP;
}

fn known(d: &Device) -> Vec<Mine> {
    d.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.boxes.clone())).unwrap_or_default()
}

/// One ask, and each line of the answer as it comes; the last one. All of it
/// on the caller's thread, so it ends with the caller, and the box then stops too
pub(crate) fn talk(rt: &tokio::runtime::Handle, t: Arc<dyn Transport>, to: NodeAddr, ask: &Value, line: &mut dyn FnMut(&Value) -> Flow) -> Result<Value, String> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let _in = rt.enter();
    let asked = rt.block_on(tokio::time::timeout(DIAL, async {
        let conn = t.dial(&to, ALPN).await.map_err(|e| e.to_string())?;
        let mut s = conn.open().await.map_err(|e| e.to_string())?;
        // a box that refuses who asks reads none of it: what it says is read all the same
        let told = s.send.write_all(ask.to_string().as_bytes()).await.is_ok() && s.send.shutdown().await.is_ok();
        Ok::<_, String>((conn, s, told))
    }));
    let (_conn, mut s, told) = asked.map_err(|e| e.to_string()).and_then(|r| r).map_err(|_| "Your box is away")?;
    let mut r = tokio::io::BufReader::new(&mut s.recv);
    loop {
        let mut l = Vec::new();
        let got = rt.block_on(tokio::time::timeout(SILENT, (&mut r).take(MOST_LINE as u64).read_until(b'\n', &mut l)));
        if !matches!(got, Ok(Ok(n)) if n > 0) {
            return Err(if told { "Your box stopped answering" } else { "Your box is away" }.into());
        }
        let v: Value = serde_json::from_slice(&l).map_err(|_| "Your box said something else")?;
        match v["type"].as_str() {
            Some("error") => return Err(v["error"].as_str().unwrap_or("Your box could not answer").chars().take(200).collect()),
            Some("done" | "state") => return Ok(v),
            _ => {
                if line(&v) == Flow::Stop {
                    return Ok(json!({ "type": "stopped" }));
                }
            }
        }
    }
}

fn ask(d: &Device, id: &str, what: &Value, line: &mut dyn FnMut(&Value) -> Flow) -> Result<Value, String> {
    let (to, _, t, rt) = d
        .with_client(|c| Ok(c.cat.boxes.iter().find(|b| b.name == id).and_then(|b| d.net.box_dial(c, b.place))))?
        .ok_or("Your box is away")?;
    talk(&rt, t, to, what, line)
}

/// Each of them asked now, at once; waits for the network
fn look(s: &Sitting) {
    let d = s.device();
    s.memory(|k: &mut Known| k.looked = Some(Instant::now()));
    let mine = match d.my_boxes() {
        Ok(m) => m,
        // what was known stays
        Err(e) => return eprintln!("AI: this account's boxes: {e}"),
    };
    let boxes: Vec<Mine> = std::thread::scope(|sc| {
        let asked: Vec<_> = mine
            .into_iter()
            .map(|b| sc.spawn(move || Mine { said: ask(d, &b.id, &json!({ "do": "state" }), &mut |_| Flow::Go).ok(), id: b.id, name: b.name }))
            .collect();
        asked.into_iter().filter_map(|t| t.join().ok()).collect()
    });
    s.memory(|k: &mut Known| k.boxes = boxes);
}

/// Looked at behind the window, and again while one fetches its model; the page is told
fn follow(d: &Device) {
    let Some(s) = d.this_sitting() else { return };
    if s.memory(|k: &mut Known| std::mem::replace(&mut k.following, true)) != Some(false) {
        return;
    }
    let began = d.behind(APP, |s| {
        loop {
            let before = known(s.device());
            look(s);
            let now = known(s.device());
            if now != before {
                tell(&json!({ "local": true }));
            }
            if !s.now() || !now.iter().any(|b| b.said.as_ref().is_some_and(|v| v["getting"] == true)) {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        s.memory(|k: &mut Known| k.following = false);
    });
    if !began {
        s.memory(|k: &mut Known| k.following = false);
    }
}

/// What the page shows of them, as last known: never waits
pub fn state(d: &Device) -> Value {
    let old = d.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.looked.is_none_or(|t| t.elapsed() > OLD)));
    if old == Some(true) {
        follow(d);
    }
    let view = |b: Mine| json!({ "id": b.id, "name": b.name, "up": b.said.is_some(), "on": b.on(), "model": b.said.as_ref().map(|v| &v["model"]), "getting": b.said.as_ref().is_some_and(|v| v["getting"] == true), "error": b.said.as_ref().map(|v| &v["error"]) });
    json!(known(d).into_iter().map(view).collect::<Vec<_>>())
}

/// AI turned `on` or `off` on a box, and `get`, `stop` or `remove` of its model
pub fn model(d: &Device, id: &str, what: &str) -> Result<Value, String> {
    let said = ask(d, id, &json!({ "do": what }), &mut |_| Flow::Go)?;
    if let Some(s) = d.this_sitting() {
        s.memory(|k: &mut Known| {
            for b in k.boxes.iter_mut().filter(|b| b.id == id) {
                b.said = Some(said.clone());
            }
        });
    }
    follow(d);
    Ok(json!({ "ok": true }))
}

pub fn candidates(d: &Device) -> Vec<Candidate> {
    known(d)
        .iter()
        .filter_map(|b| Some(Candidate { route: Route::Own, name: b.id.clone(), model: b.ready()?.into(), rank: 80, good: true, wait: 3.0, speed: 8.0, proof: Proof::Own }))
        .collect()
}

/// After an unlock the network takes a moment: waited for, behind the
/// window, by an answer that is a box's to give
pub fn wait_for(s: &Sitting, go: &dyn Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while candidates(s.device()).is_empty() && s.now() && go() && Instant::now() < until {
        look(s);
        if candidates(s.device()).is_empty() {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// The person's own box that may answer another part of the app now (Monty),
/// by the settings of AI. The boxes are asked first when none is known; that
/// waits for the network
pub fn own(s: &Sitting) -> Option<String> {
    let d = s.device();
    let set = d.ai_settings();
    if !set.on || !set.where_.allows(Route::Own) {
        return None;
    }
    if candidates(d).is_empty() {
        look(s);
    }
    known_own(d)
}

/// As `own`, of what is known by now: nothing is asked of the network
pub fn known_own(d: &Device) -> Option<String> {
    let set = d.ai_settings();
    (set.on && set.where_.allows(Route::Own)).then(|| candidates(d).into_iter().next().map(|c| c.name))?
}

/// `what` asked of the box `own` gave; each line of its answer, its signs of
/// life too, and the last one. For this sitting only
pub fn ask_own(s: &Sitting, id: &str, what: &Value, line: &mut dyn FnMut(&Value) -> Flow) -> Result<Value, String> {
    ask(s.device(), id, what, &mut |v| if s.now() { line(v) } else { Flow::Stop })
}

/// What a box is sent of a chat: its words, and nothing else of it or of the person
fn chat(job: &Job, remember: bool) -> Result<Value, String> {
    let Job::Generate { messages, tools, limits, .. } = job else { return Err("your box answers chats".into()) };
    if messages.iter().any(|m| m.has_images()) {
        return Err("The model on your box reads text only".into());
    }
    if !tools.is_empty() {
        return Err("The model on your box uses no tools".into());
    }
    let turns: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role, "text": m.joined() })).collect();
    Ok(json!({ "do": "answer", "messages": turns, "most": limits.max_output, "keep": remember }))
}

pub fn run(d: &Device, on: &Candidate, job: &Job, remember: bool, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
    let what = chat(job, remember)?;
    let name = known(d).into_iter().find(|b| b.id == on.name).map(|b| b.name);
    let done = ask(d, &on.name, &what, &mut |v| out(Event::Text { text: v["text"].as_str().unwrap_or_default().into() }))?;
    Ok(ended(&done, name))
}

fn ended(done: &Value, name: Option<String>) -> (Done, Ran) {
    let n = |k: &str| done[k].as_u64().unwrap_or(0).min(u32::MAX.into()) as u32;
    let finish = if done["type"] == "stopped" { Finish::Stopped } else if done["whole"] == true { Finish::Stop } else { Finish::Length };
    let model = serde_json::from_value::<ModelRef>(done["model"].clone()).ok();
    (Done { usage: Usage { prompt: n("prompt"), output: n("output") }, finish }, Ran { model, name, ..Default::default() })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_ai::runtime::backend::{Limits, Message, Part, Role};
    use commonty_transport::mem::Hub;
    use commonty_transport::{Kind, NodeKey, Peer, Roster};
    use std::io::{Read, Write};
    use std::sync::mpsc;
    use std::os::unix::net::UnixListener;

    fn job(parts: Vec<Part>) -> Job {
        let mut m = Message::text(Role::User, "hello");
        m.parts.extend(parts);
        Job::Generate { messages: vec![m], tools: vec![], limits: Limits { max_output: 9, ..Default::default() }, slot: None, shape: None, start: false }
    }

    /// A box whose AI answers with these lines, and holds the line open after them
    fn a_box(rt: &tokio::runtime::Runtime, dir: &std::path::Path, lines: &'static [&'static str]) -> (Arc<dyn Transport>, NodeAddr, mpsc::Receiver<String>) {
        let (asked, asks) = mpsc::channel();
        let l = UnixListener::bind(dir.join("answer")).unwrap();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut ask = String::new();
                c.read_to_string(&mut ask).unwrap();
                asked.send(ask).unwrap();
                for l in lines {
                    writeln!(c, "{l}").unwrap();
                }
                while writeln!(c, r#"{{"type":"alive"}}"#).is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                asked.send("gone".into()).unwrap();
            }
        });
        for mine in ["owner", "on"] {
            std::fs::write(dir.join(mine), "07".repeat(32)).unwrap();
        }
        let paths = commonty_storage_net::ai::Paths { answer: dir.join("answer"), files: dir.join("files"), owner: dir.join("owner"), on: dir.join("on") };
        let (hub, roster) = (Hub::new(), Roster::new());
        let (b, d) = (NodeKey([1; 32]), NodeKey([2; 32]));
        roster.set(b, Peer { kind: Kind::Box, name: String::new(), owner: String::new() });
        roster.set(d, Peer { kind: Kind::Device, name: String::new(), owner: String::new() });
        let (at, mine) = (hub.node(b, roster.clone(), vec![ALPN.to_vec()]), hub.node(d, roster, vec![]));
        let ai = commonty_storage_net::ai::Ai::new(paths, Arc::new(|_, _| true));
        rt.spawn(async move {
            while let Some(c) = at.accept().await {
                tokio::spawn(ai.clone().answer(c));
            }
        });
        (mine, NodeAddr::new(b), asks)
    }

    #[test]
    fn a_chat_goes_to_the_box_and_its_words_come_back() {
        let (dir, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let (t, to, asks) = a_box(&rt, dir.path(), &[
            r#"{"type":"wait","before":1}"#,
            r#"{"type":"text","text":"one "}"#,
            r#"{"type":"text","text":"two"}"#,
            r#"{"type":"done","prompt":5,"output":2,"whole":true,"model":{"id":"gpt-oss-20b","quant":"MXFP4","sha256":"27"}}"#,
        ]);
        let mut text = String::new();
        let done = talk(rt.handle(), t, to, &chat(&job(vec![]), true).unwrap(), &mut |v| {
            text += v["text"].as_str().unwrap_or("");
            Flow::Go
        })
        .unwrap();
        // only the words, and what bounds the answer: no name, no id of a chat
        assert_eq!(serde_json::from_str::<Value>(&asks.recv().unwrap()).unwrap(), json!({ "do": "answer", "messages": [{ "role": "user", "text": "hello" }], "most": 9, "keep": true }));
        assert_eq!(text, "one two");
        let (d, ran) = ended(&done, Some("home".into()));
        assert_eq!((d.usage.output, d.finish, ran.model.unwrap().id, ran.name), (2, Finish::Stop, "gpt-oss-20b".into(), Some("home".into())));
    }

    #[test]
    fn a_stop_here_stops_the_box_and_its_refusal_is_said() {
        let (dir, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let (t, to, asks) = a_box(&rt, dir.path(), &[r#"{"type":"text","text":"one "}"#]);
        let done = talk(rt.handle(), t.clone(), to.clone(), &json!({ "do": "answer" }), &mut |_| Flow::Stop).unwrap();
        assert_eq!(ended(&done, None).0.finish, Finish::Stopped);
        asks.recv().unwrap();
        assert_eq!(asks.recv_timeout(Duration::from_secs(20)).unwrap(), "gone");
        // the box is someone else's now
        std::fs::remove_file(dir.path().join("owner")).unwrap();
        // however much is still being told to it
        for much in [0, 200_000] {
            let said = talk(rt.handle(), t.clone(), to.clone(), &json!({ "do": "answer", "messages": "x".repeat(much) }), &mut |_| Flow::Go).unwrap_err();
            assert!(said.contains("owner"), "{said}");
        }
    }

    #[test]
    fn a_box_is_off_until_it_says_otherwise() {
        let on = |said: Option<Value>| Mine { id: String::new(), name: String::new(), said }.on();
        assert!(!on(None) && !on(Some(json!({ "type": "state", "on": false }))));
        assert!(on(Some(json!({ "type": "state", "model": null }))));
    }

    #[test]
    fn a_picture_is_not_sent_and_a_chat_stays_on_a_device_that_has_a_model() {
        assert!(chat(&job(vec![Part::Image { mime: "image/png".into(), data: String::new() }]), true).is_err());
        let c = |route| Candidate { route, name: String::new(), model: "m".into(), rank: 1, good: true, wait: 0.0, speed: 1.0, proof: Proof::Own };
        let routes = |mut l: commonty_ai::route::Limit, all: &[Candidate]| {
            crate::here_first(&mut l, all);
            l.routes
        };
        let own = commonty_ai::route::Limit { routes: Some(vec![Route::Own]), ..Default::default() };
        assert_eq!(routes(Default::default(), &[c(Route::Device), c(Route::Own)]), Some(vec![Route::Device]));
        assert_eq!(routes(Default::default(), &[c(Route::Own)]), None);
        assert_eq!(routes(own, &[c(Route::Device), c(Route::Own)]), Some(vec![Route::Own]));
    }

    #[test]
    fn a_program_gets_the_boxs_model_by_its_name_and_is_told_where_it_ran() {
        let c = |route, model: &str| Candidate { route, name: String::new(), model: model.into(), rank: 1, good: true, wait: 0.0, speed: 1.0, proof: Proof::Own };
        let both = [c(Route::Device, "small"), c(Route::Own, "large")];
        let runs = |model: Option<&str>, all: &[Candidate]| {
            let mut l = commonty_ai::route::Limit { model: model.map(String::from), ..Default::default() };
            crate::here_first(&mut l, all);
            crate::endpoint::runs_on(&Default::default(), &l, all)
        };
        assert_eq!(runs(Some("large"), &both).as_deref(), Some("own"));
        assert_eq!(runs(Some("small"), &both).as_deref(), Some("device"));
        assert_eq!(runs(None, &both).as_deref(), Some("device"));
        assert_eq!(runs(None, &both[1..]).as_deref(), Some("own"));
        assert_eq!(runs(Some("another"), &both), None);
    }
}
