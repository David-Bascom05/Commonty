//! What the engine promises the app, one promise a
//! test. The stand-in's words come from the real lines, commits and threads.

use crate::pack::{self, File, Part};
use crate::engine::{Models, Translator};
use crate::standin::{Plan, Script, SCRIPT};
use crate::{Engine, Error, Event, Lang, Talk, Tongue};
use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TALK: Talk = Talk { theirs: Lang::Zh, mine: Lang::En, listen_only: false };
const SECOND: usize = 16_000;

fn thread(work: Box<dyn FnOnce() + Send>) -> bool {
    std::thread::spawn(work);
    true
}

fn engine() -> Engine {
    Engine::stand_in(Plan::default()).unwrap()
}

/// A talk of so many seconds, fed as fast as it goes
fn talk(engine: &Engine, talk: Talk, seconds: usize) -> Vec<Event> {
    let events = engine.start(talk, &thread).unwrap();
    for _ in 0..seconds {
        engine.feed(&[0; SECOND]);
    }
    engine.stop();
    events.iter().collect()
}

fn whole(events: &[Event], heard: bool) -> BTreeMap<u64, (Lang, String)> {
    let mut out = BTreeMap::new();
    for e in events {
        match e {
            Event::Heard { line, lang, solid, .. } if heard => drop(out.insert(*line, (*lang, solid.clone()))),
            Event::Translated { line, lang, solid, .. } if !heard => drop(out.insert(*line, (*lang, solid.clone()))),
            _ => {}
        }
    }
    out
}

#[test]
fn both_sides_are_heard_and_translated_line_by_line() {
    let events = talk(&engine(), TALK, 28);
    let (heard, translated) = (whole(&events, true), whole(&events, false));
    for (i, (said, translation)) in SCRIPT.iter().enumerate() {
        let (from, to) = if i % 2 == 0 {
            (Lang::Zh, Lang::En)
        } else {
            (Lang::En, Lang::Zh)
        };
        assert_eq!(heard[&(i as u64)], (from, said.to_string()));
        assert_eq!(translated[&(i as u64)], (to, translation.to_string()));
    }
}

#[test]
fn solid_words_only_grow() {
    let engine = engine();
    let from = engine.start(TALK, &thread).unwrap();
    // half a line, and its translation waited for: fed all at once, a slow
    // thread may only ever see finished lines, with nothing left to change
    engine.feed(&[0; 2 * SECOND]);
    let mut events = Vec::new();
    while !matches!(events.last(), Some(Event::Translated { .. })) {
        events.push(from.recv_timeout(Duration::from_secs(30)).expect("a half line is translated"));
    }
    for _ in 2..25 {
        engine.feed(&[0; SECOND]);
    }
    engine.stop();
    events.extend(from.iter());
    let mut solid: BTreeMap<(bool, u64), String> = BTreeMap::new();
    let mut open_seen = false;
    for e in &events {
        let (key, new, open) = match e {
            Event::Heard { line, solid, open, .. } => ((true, *line), solid, open),
            Event::Translated { line, solid, open, .. } => ((false, *line), solid, open),
            _ => continue,
        };
        open_seen |= !open.is_empty();
        let before = solid.insert(key, new.clone()).unwrap_or_default();
        assert!(new.starts_with(&before), "{before:?} became {new:?}");
    }
    assert!(open_seen, "words that may still change are given too");
}

#[test]
fn a_line_ends_once_with_all_of_it_solid() {
    let events = talk(&engine(), TALK, 20);
    let mut done = Vec::new();
    for e in &events {
        match e {
            Event::Heard { line, .. } | Event::Translated { line, .. } => {
                assert!(!done.contains(line))
            }
            Event::Done { line } => done.push(*line),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(done, (0..done.len() as u64).collect::<Vec<_>>());
    assert!(done.len() >= 3);
}

#[test]
fn listen_only_never_translates_my_own_words() {
    let events = talk(&engine(), Talk { listen_only: true, ..TALK }, 25);
    assert!(whole(&events, true).values().any(|(lang, _)| *lang == Lang::En), "mine are still written down");
    assert!(whole(&events, false).values().all(|(lang, _)| *lang == Lang::En));
}

#[test]
fn feeding_never_waits_and_never_grows_without_end() {
    let engine = Engine::stand_in(Plan {
        slow: Duration::from_millis(300),
        ..Plan::default()
    })
    .unwrap();
    let events = engine.start(TALK, &thread).unwrap();
    let from = Instant::now();
    for _ in 0..600 {
        engine.feed(&[0; SECOND]); // ten minutes at once: far more than may wait
    }
    assert!(from.elapsed() < Duration::from_secs(5));
    engine.stop();
    assert!(events.iter().any(|e| matches!(e, Event::Behind { lost_ms, .. } if lost_ms > 0)), "lost sound is told");
}

#[test]
fn feeding_does_not_wait_for_a_talk_that_is_ending() {
    let engine = std::sync::Arc::new(
        Engine::stand_in(Plan {
            slow: Duration::from_millis(1500),
            ..Plan::default()
        })
        .unwrap(),
    );
    let _events = engine.start(TALK, &thread).unwrap();
    engine.feed(&[0; SECOND]);
    let stopping = std::thread::spawn({
        let engine = engine.clone();
        move || engine.stop()
    });
    while !stopping.is_finished() {
        let from = Instant::now();
        engine.feed(&[0; 160]);
        assert!(from.elapsed() < Duration::from_millis(1000));
        std::thread::sleep(Duration::from_millis(5));
    }
    stopping.join().unwrap();
}

#[test]
fn what_is_fed_while_muted_is_not_heard() {
    let engine = engine();
    let events = engine.start(TALK, &thread).unwrap();
    engine.mute(true);
    engine.feed(&[0; SECOND * 10]);
    engine.stop();
    assert_eq!(events.iter().count(), 0);
}

#[test]
fn one_talk_at_a_time_and_another_after_it() {
    let engine = engine();
    let first = engine.start(TALK, &thread).unwrap();
    assert_eq!(engine.start(TALK, &thread).err(), Some(Error::Busy));
    engine.stop();
    drop(first);
    let events = talk(&engine, TALK, 8);
    assert_eq!(
        whole(&events, true)[&0].1,
        SCRIPT[0].0,
        "each talk starts afresh, its lines from 0"
    );
}

#[test]
fn two_languages_must_differ() {
    assert_eq!(engine().start(Talk { theirs: Lang::En, ..TALK }, &thread).err(), Some(Error::Languages));
}

#[test]
fn a_model_that_breaks_ends_the_talk_with_a_sentence() {
    let engine = Engine::stand_in(Plan {
        break_after: Some(3),
        ..Plan::default()
    })
    .unwrap();
    let events: Vec<Event> = {
        let receiver: Receiver<Event> = engine.start(TALK, &thread).unwrap();
        for _ in 0..20 {
            engine.feed(&[0; SECOND]);
        }
        receiver.iter().collect() // ends though nobody called `stop`
    };
    let failed = events.iter().filter(|e| matches!(e, Event::Failed { .. })).count();
    assert_eq!(failed, 1);
    let Some(Event::Failed { say, .. }) = events.last() else { panic!("{:?}", events.last()) };
    assert_eq!(say, "The translator stopped working. Start it again.");
    engine.stop();
    assert_eq!(engine.start(TALK, &thread).err(), Some(Error::NotLoaded));
}

#[test]
fn after_unload_nothing_runs() {
    let engine = engine();
    let events = engine.start(TALK, &thread).unwrap();
    engine.unload();
    assert_eq!(events.iter().count(), 0, "the talk is over");
    engine.feed(&[0; SECOND]);
    assert_eq!(engine.start(TALK, &thread).err(), Some(Error::NotLoaded));
}

#[test]
fn dropping_it_ends_the_talk() {
    let engine = engine();
    let events = engine.start(TALK, &thread).unwrap();
    engine.feed(&[0; SECOND * 5]);
    drop(engine);
    assert!(matches!(events.iter().last(), Some(Event::Done { .. })), "and what was fed is still translated");
}

#[test]
fn nobody_reading_the_events_does_not_stop_it() {
    let engine = engine();
    drop(engine.start(TALK, &thread).unwrap());
    engine.feed(&[0; SECOND * 5]);
    engine.stop();
    assert!(engine.start(TALK, &thread).is_ok());
}

#[test]
fn the_events_json_is_as_the_screen_reads_it() {
    let json = |e: &Event| serde_json::to_string(e).unwrap();
    let heard = Event::Heard { line: 3, lang: Lang::Zh, solid: "你好".into(), open: String::new() };
    assert_eq!(json(&heard), r#"{"event":"heard","line":3,"lang":"zh","solid":"你好","open":""}"#);
    let error = Error::Memory { need_mb: 1930, free_mb: 900 };
    let failed = Event::Failed { say: error.to_string(), error };
    assert!(json(&failed).starts_with(r#"{"event":"failed","error":{"kind":"memory","need_mb":1930,"free_mb":900},"say":"Not enough free memory"#));
    assert_eq!(serde_json::from_str::<Talk>(r#"{"theirs":"zh","mine":"en"}"#).unwrap(), TALK);
}

#[test]
fn every_file_of_the_pack_has_a_hash_a_model_and_a_licence_with_its_words() {
    let pack = pack::pack();
    for f in &pack.files {
        assert!(f.size > 0 && f.sha256.len() == 64 && f.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!f.name.contains('/') && !f.name.contains('\\') && !f.name.starts_with('.'), "a name, never a path");
        let model = pack.models.iter().find(|m| m.name == f.model).expect("its model is listed");
        assert!(pack::licence_text(&model.licence).is_some_and(|t| t.len() > 500));
    }
}

#[test]
fn a_file_that_is_not_the_right_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x");
    std::fs::write(&path, "abc").unwrap();
    let file = |sha256: &str, size| File { name: "x".into(), size, sha256: sha256.into(), part: Part::Listen, model: String::new() };
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(file(abc, 3).check(&path), Ok(()));
    let wrong = Err(Error::Models { file: "x".into() });
    assert_eq!(file(abc, 4).check(&path), wrong);
    assert_eq!(file(&abc.replace('b', "c"), 3).check(&path), wrong);
    assert_eq!(file(abc, 3).check(&dir.path().join("none")), wrong);
}

#[test]
fn abandoning_returns_at_once_and_says_nothing_more() {
    let engine = Engine::stand_in(Plan { slow: Duration::from_millis(800), ..Plan::default() }).unwrap();
    let events = engine.start(TALK, &thread).unwrap();
    for _ in 0..20 {
        engine.feed(&[0; SECOND]);
    }
    events.recv().unwrap();
    let from = Instant::now();
    engine.abandon();
    assert!(from.elapsed() < Duration::from_millis(200), "{:?}", from.elapsed());
    let _sent_before: Vec<_> = events.try_iter().collect();
    assert_eq!(events.iter().count(), 0, "nothing is sent after it");
    // the next talk waits for the line that was being worked on, and runs
    let events = engine.start(TALK, &thread).unwrap();
    engine.feed(&[0; SECOND]);
    assert!(events.recv_timeout(Duration::from_secs(10)).is_ok());
}

#[test]
fn a_talk_that_gets_no_thread_is_refused_and_the_models_stay() {
    let engine = engine();
    for first in [false, true] {
        let given = std::cell::Cell::new(first);
        // the second time the first half begins, and the other does not
        let begin = |work: Box<dyn FnOnce() + Send>| given.replace(false) && thread(work);
        assert!(matches!(engine.start(TALK, &begin), Err(Error::Broke { .. })));
    }
    assert!(!talk(&engine, TALK, 8).is_empty());
}

#[test]
fn dropping_it_waits_for_nothing() {
    let engine = Engine::stand_in(Plan { slow: Duration::from_millis(1500), ..Plan::default() }).unwrap();
    let events = engine.start(TALK, &thread).unwrap();
    engine.feed(&[0; SECOND * 5]);
    events.recv().unwrap();
    engine.abandon();
    let from = Instant::now();
    drop(engine);
    assert!(from.elapsed() < Duration::from_millis(500), "{:?}", from.elapsed());
}

#[test]
fn solid_words_say_how_long_after_their_sound_they_came() {
    let slow = 200;
    let engine = Engine::stand_in(Plan { slow: Duration::from_millis(slow), ..Plan::default() }).unwrap();
    let events = engine.start(TALK, &thread).unwrap();
    // at the pace of speech: sound is dated by its length
    for _ in 0..40 {
        engine.feed(&[0; SECOND / 10]);
        std::thread::sleep(Duration::from_millis(100));
    }
    engine.stop();
    let events: Vec<Event> = events.iter().collect();
    let mut had = String::new();
    let mut told = 0;
    for e in &events {
        let Event::Translated { line: 0, solid, after_ms, .. } = e else { continue };
        assert_eq!(*after_ms > 0, solid.len() > had.len(), "{e:?}");
        assert!(*after_ms == 0 || *after_ms >= slow, "a translation's time is in it: {e:?}");
        told += usize::from(*after_ms > 0);
        had.clone_from(solid);
    }
    assert!(told > 0);
}

/// Always the same translation; the second time it stops on the way until told
struct Halting(usize, Receiver<()>);

impl Translator for Halting {
    fn translate(&mut self, _: Lang, _: Lang, _: &str, _: &str, _: bool, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.0 += 1;
        made("Hello there my");
        if self.0 == 2 {
            let _ = self.1.recv_timeout(Duration::from_secs(10));
        }
        Ok("Hello there my friend".into())
    }

    fn write(&mut self, _: &Tongue, _: &str, _: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        Err(Error::Unsupported)
    }
}

#[test]
fn solid_words_are_sent_while_the_rest_is_still_made() {
    let (go, wait) = std::sync::mpsc::channel();
    let engine = Engine::of(Models { recogniser: Box::new(Script::default()), translator: Box::new(Halting(0, wait)) });
    let events = engine.start(TALK, &thread).unwrap();
    let from = Instant::now();
    let solid = loop {
        // a little at a time: only the newest words of a line are translated
        engine.feed(&[0; SECOND / 10]);
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Translated { solid, .. }) if !solid.is_empty() => break solid,
            _ => assert!(from.elapsed() < Duration::from_secs(8)),
        }
    };
    // the last word may still grow
    assert_eq!(solid, "Hello there");
    go.send(()).unwrap();
    engine.abandon();
}

#[test]
fn written_text_is_translated_between_talks() {
    let engine = engine();
    let (said, translation) = SCRIPT[0];
    let mut told = String::new();
    assert_eq!(engine.write(Lang::En.into(), said, &mut |made| { told = made.into(); true }).as_deref(), Ok(translation));
    assert_eq!(told, translation);
    assert_eq!(engine.write(Tongue::of("es").unwrap(), "Where is the station?", &mut |_| true).as_deref(), Ok("¿Dónde está la estación?"));
    let events = engine.start(TALK, &thread).unwrap();
    // and in one, whose own words come all the same
    assert_eq!(engine.write(Lang::En.into(), said, &mut |_| true).as_deref(), Ok(translation));
    engine.feed(&vec![0; SECOND * 5]);
    engine.stop();
    assert!(events.iter().any(|e| matches!(e, Event::Translated { solid, .. } if solid == translation)));
    assert!(engine.write(Lang::En.into(), said, &mut |_| true).is_ok());
}

#[test]
fn a_model_that_breaks_at_written_text_is_let_go() {
    for told_panics in [false, true] {
        let engine = Engine::stand_in(Plan { break_after: (!told_panics).then_some(0), ..Plan::default() }).unwrap();
        let broke = engine.write(Lang::En.into(), SCRIPT[0].0, &mut |_| { assert!(!told_panics); true });
        assert!(matches!(broke, Err(Error::Broke { .. })));
        assert_eq!(engine.write(Lang::En.into(), SCRIPT[0].0, &mut |_| true), Err(Error::NotLoaded));
    }
}

#[test]
fn a_piece_no_longer_wanted_stops_there_and_gives_the_models_back() {
    let engine = Engine::stand_in(Plan { slow: Duration::from_secs(60), ..Plan::default() }).unwrap();
    let begun = Instant::now();
    assert!(matches!(engine.write(Lang::En.into(), SCRIPT[0].0, &mut |_| false), Err(Error::Broke { .. })));
    assert!(begun.elapsed() < Duration::from_secs(30));
    assert_eq!(engine.write(Lang::En.into(), SCRIPT[0].0, &mut |_| true), Err(Error::NotLoaded));
}

#[test]
fn a_talk_that_ends_leaves_no_written_text_waiting() {
    let engine = Arc::new(Engine::stand_in(Plan { slow: Duration::from_millis(5), ..Plan::default() }).unwrap());
    for _ in 0..20 {
        let _events = engine.start(TALK, &thread).unwrap();
        let writing = std::thread::spawn({
            let engine = engine.clone();
            move || engine.write(Lang::En.into(), SCRIPT[0].0, &mut |_| true)
        });
        engine.feed(&[0; SECOND / 2]);
        engine.abandon();
        assert_eq!(writing.join().unwrap().as_deref(), Ok(SCRIPT[0].1), "it is written after the talk");
    }
}
