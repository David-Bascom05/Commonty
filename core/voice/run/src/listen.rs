//! What of a dictation is recognised while it is spoken (docs/design/dictation.md, Speed): a thread gives the engine what has been
//! said so far, again and again, so that at the end only the last piece is left. The engine keeps what it made of it (`Job`, `more`): the
//! sound it has read, and its words as a guess to check. A stretch that is as long as the engine takes at once is recognised for good, and
//! is not given again. Whoever lets go of the shortcut never waits for a pass: the one that runs is ended.
use crate::Engines;
use commonty_ai_engine::asr_lang::windows;
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec, Usage};
use commonty_voice::audio::AudioBuffer;
use commonty_voice::models;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A pass begins a second after the last one began, or half as long as that one took after its end: a slow computer has a third of
/// the time to itself.
const EVERY: Duration = Duration::from_millis(1000);
/// A pass that takes longer than this is too slow for words that are shown while they are spoken: none are. An engine that cannot be
/// stopped in the middle of one is then kept for the end.
const SHOWN_MOST: Duration = Duration::from_millis(600);
/// Nothing is asked for before this much has been said
const LEAST: usize = 16_000 * 3 / 2;

const GOING: u8 = 0;
const ENDED: u8 = 1;
const THROWN_AWAY: u8 = 2;

/// The languages the person speaks and the words to expect
pub type Hint = (Vec<String>, Vec<String>);

/// What is known of a recording when it ends: its first `upto` samples are recognised for good, as `events`, with this hint.
#[derive(Default)]
pub struct Known {
    upto: usize,
    events: Vec<Event>,
    hint: Hint,
}

pub struct Listening {
    engines: Arc<Mutex<Option<Arc<Engines>>>>,
    state: Arc<AtomicU8>,
    thread: std::thread::JoinHandle<Known>,
}

impl Listening {
    /// `heard` is given the words so far, when this computer is quick enough to show them.
    pub fn begin(engines: Arc<Mutex<Option<Arc<Engines>>>>, buf: Arc<Mutex<AudioBuffer>>, heard: Arc<Mutex<String>>, hint: Hint) -> Listening {
        let state = Arc::new(AtomicU8::new(GOING));
        let (e, s) = (engines.clone(), state.clone());
        // ends with the recording (`state`)
        let thread = std::thread::spawn(move || listen(&e, &buf, &heard, hint, &s));
        Listening { engines, state, thread }
    }

    /// The recording has ended: the pass that runs is ended, and what is known of the recording given back.
    pub fn end(self) -> Known {
        self.state.store(ENDED, Relaxed);
        let stopping = |on| {
            // an engine that is still being loaded has no pass to end
            if let Some(e) = self.engines.try_lock().ok().and_then(|e| e.clone()) {
                e.ears.stopping(on);
            }
        };
        // said again until the thread is done: it may have been about to begin a pass
        while !self.thread.is_finished() {
            stopping(true);
            std::thread::sleep(Duration::from_millis(3));
        }
        stopping(false);
        self.thread.join().unwrap_or_default()
    }

    /// The recording is thrown away: nothing is waited for, and the thread has the engine let go of what it kept.
    pub fn throw_away(self) {
        self.state.store(THROWN_AWAY, Relaxed);
        // an engine that is still being loaded has no pass to end
        if let Some(e) = self.engines.try_lock().ok().and_then(|e| e.clone()) {
            e.ears.stopping(true);
        }
    }
}

fn listen(engines: &Mutex<Option<Arc<Engines>>>, buf: &Mutex<AudioBuffer>, heard: &Mutex<String>, hint: Hint, state: &AtomicU8) -> Known {
    let mut known = Known { hint, ..Known::default() };
    let (mut next, mut shown) = (Instant::now() + EVERY, true);
    let mut asked = None;
    while state.load(Relaxed) == GOING {
        if Instant::now() < next {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        next = Instant::now() + Duration::from_millis(50);
        let Some(engine) = engines.lock().unwrap_or_else(|e| e.into_inner()).clone() else { continue };
        let mut pcm = {
            let b = buf.lock().unwrap_or_else(|e| e.into_inner());
            b.samples()[known.upto..].to_vec()
        };
        if pcm.len() < LEAST {
            continue;
        }
        // more than the engine takes at once: its first stretch is what it will be, and is recognised for good
        let first = windows(&pcm)[0].1;
        let whole = first < pcm.len();
        if whole {
            pcm[first..].iter_mut().for_each(|s| *s = 0.0);
            pcm.truncate(first);
        }
        let begun = Instant::now();
        let job = Job::Transcribe { pcm, languages: known.hint.0.clone(), context: known.hint.1.clone(), more: !whole };
        let mut events = Vec::new();
        let ran = engine.ears.run(&job, &mut |e| {
            events.push(e);
            Flow::Go
        });
        // the samples are the person's: gone as soon as the model has had them
        if let Job::Transcribe { mut pcm, .. } = job {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        let took = begun.elapsed();
        asked = Some(engine.clone());
        match ran {
            Ok(done) if done.finish != Finish::Stopped => {}
            Ok(_) => continue,
            Err(_) => break,
        }
        shown &= took <= SHOWN_MOST;
        if !shown {
            // none rather than the first few, standing still while the person goes on
            heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        // Whisper keeps nothing of a pass, and cannot be ended in one
        if !shown && (models::needs_whisper(&known.hint.0) || !engine.ears.stopping(false)) {
            break;
        }
        if whole {
            known.events.extend(events.iter().cloned().map(|e| later(e, known.upto)));
            known.upto += first;
        }
        if shown && state.load(Relaxed) == GOING {
            let so_far = if whole { &known.events[..] } else { &events[..] };
            let before = if whole { &[][..] } else { &known.events[..] };
            *heard.lock().unwrap_or_else(|e| e.into_inner()) = before.iter().chain(so_far).filter_map(words).collect::<Vec<_>>().join(" ");
        }
        next = if whole { Instant::now() } else { (begun + EVERY).max(Instant::now() + took / 2) };
    }
    if state.load(Relaxed) == THROWN_AWAY {
        if let Some(e) = asked {
            e.ears.stopping(false);
            let _ = e.ears.clear(0);
        }
    }
    known
}

fn words(e: &Event) -> Option<&str> {
    match e {
        Event::Segment { text, .. } => Some(text.trim()),
        _ => None,
    }
}

/// An event of the samples from `from` on, in the time of the whole recording
fn later(e: Event, from: usize) -> Event {
    let by = from as f32 / 16_000.0;
    match e {
        Event::Segment { start, end, text, lang } => Event::Segment { start: start + by, end: end + by, text, lang },
        e => e,
    }
}

/// The engine for a recording whose beginning is known: it is asked for the rest alone.
pub struct Rest<'a> {
    pub ears: &'a dyn Backend,
    pub known: Known,
}

impl Backend for Rest<'_> {
    fn describe(&self) -> Described {
        self.ears.describe()
    }
    fn load(&self, spec: &LoadSpec, path: &Path, projector: Option<&Path>) -> Result<(), Error> {
        self.ears.load(spec, path, projector)
    }
    fn unload(&self) {
        self.ears.unload();
    }
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let Job::Transcribe { pcm, languages, context, more } = job else { return self.ears.run(job, out) };
        let upto = self.known.upto;
        // what is known was asked for with other languages or words to expect: it is asked for again
        if upto == 0 || upto > pcm.len() || (languages, context) != (&self.known.hint.0, &self.known.hint.1) {
            return self.ears.run(job, out);
        }
        for e in &self.known.events {
            if out(e.clone()) == Flow::Stop {
                return Ok(Done { usage: Usage::default(), finish: Finish::Stopped });
            }
        }
        if upto == pcm.len() {
            return Ok(Done { usage: Usage::default(), finish: Finish::Stop });
        }
        let mut rest = Job::Transcribe { pcm: pcm[upto..].to_vec(), languages: languages.clone(), context: context.clone(), more: *more };
        let done = self.ears.run(&rest, &mut |e| out(later(e, upto)));
        if let Job::Transcribe { pcm, .. } = &mut rest {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        done
    }
    fn clear(&self, slot: u32) -> Result<(), Error> {
        self.ears.clear(slot)
    }
    fn stopping(&self, on: bool) -> bool {
        self.ears.stopping(on)
    }
}
