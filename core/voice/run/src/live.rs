//! A dictation is written down while it is spoken (docs/design/dictation.md, Written while it is spoken): a thread gives
//! the engine what has been said so far, at each pause and about once a second, piece by piece
//! (`commonty_voice::pauses`; a sentence that is whole is a piece). The engine goes on from where it was, so at the end only the last stretch is left, and a
//! piece that was whole before the end is not asked for again.
use crate::Engines;
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec, Usage};
use commonty_voice::audio::AudioBuffer;
use commonty_voice::pauses::{Pauses, Piece};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often the thread looks at what was said.
const LOOK_EVERY: Duration = Duration::from_millis(20);
/// While the person goes on without a pause, the engine is asked again when this much more was said.
const EVERY: usize = 16_000;
/// From this length on it is worth looking for the end of a sentence in what is spoken now.
const LONG: usize = 16_000 * 4;
/// A computer that takes longer than this for one pass does not hear while it is spoken: the engine is kept for the end.
const PASS_MOST: Duration = Duration::from_millis(1100);
/// An engine in a process of its own may lag behind a little: a pass that is not wanted any more at the end is given up.
const PASS_MOST_ON: Duration = Duration::from_millis(4000);

#[derive(Default)]
struct State {
    over: bool,
    pauses: Pauses,
    /// the piece the engine is asked for now
    asked: Option<Piece>,
    /// it has the turn: the engine is at it
    running: bool,
    /// it is not wanted any more, and the engine had not begun with it
    unwanted: bool,
    /// what was heard of each piece, the last answer of each
    heard: Vec<(Piece, Vec<Event>)>,
    /// the words after the last sentence that was set apart, until the next answer has them
    after: String,
}

impl State {
    fn of(&self, p: Piece) -> Option<&Vec<Event>> {
        self.heard.iter().find(|h| h.0 == p).map(|h| &h.1)
    }

    fn text(&self) -> String {
        let all: Vec<String> = self.heard.iter().map(|h| commonty_voice::marks::without(&words(&h.1))).chain([self.after.clone()]).filter(|t| !t.is_empty()).collect();
        all.join(" ")
    }
}

fn words(events: &[Event]) -> String {
    let all: Vec<&str> = events.iter().filter_map(|e| if let Event::Segment { text, .. } = e { Some(text.trim()) } else { None }).collect();
    all.join(" ").trim().to_string()
}

/// Whether the text ends as a sentence does.
fn is_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', '»', ')', '」']).ends_with(['.', '?', '!', '。', '？', '！'])
}

/// The answers for the piece being spoken that ended in a pause and with a whole sentence.
#[derive(Default)]
struct Sentences(Vec<(Piece, Vec<Event>)>);

impl Sentences {
    /// A new answer for `piece`. If it begins with an earlier one and goes on after it, the person has said more and the sentence
    /// still ends there: it is whole. Gives that piece, its answer, and the words after it.
    fn heard(&mut self, piece: Piece, events: &[Event], paused: bool) -> Option<(Piece, Vec<Event>, String)> {
        self.0.retain(|s| s.0.0 == piece.0 && s.0.1 < piece.1);
        let text = words(events);
        let whole = self.0.iter().rposition(|s| text.strip_prefix(words(&s.1).as_str()).is_some_and(|rest| rest.chars().any(char::is_alphanumeric)));
        if let Some(i) = whole {
            let (p, e) = self.0.swap_remove(i);
            self.0.clear();
            let after = text[words(&e).len()..].trim().to_string();
            return Some((p, e, after));
        }
        if paused && is_sentence(&text) {
            self.0.push((piece, events.to_vec()));
        }
        None
    }
}

/// Whose turn it is with the engine. It does one thing at a time, and a pass that is not wanted any more is given up by telling the
/// engine to hurry (`Backend::hurry`), which ends whatever it does then: so that is said only by whoever has the turn. A recording may
/// still be worked out while the next one is spoken.
#[derive(Default)]
pub(crate) struct Turn {
    now: Mutex<()>,
    /// how many wait with the last pass of a recording that has ended: a pass for the words shown lets them go first
    last: AtomicUsize,
}

/// An engine that waits for its turn.
pub(crate) struct InTurn<'a> {
    pub ears: &'a dyn Backend,
    pub turn: &'a Turn,
}

impl Backend for InTurn<'_> {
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
        self.turn.last.fetch_add(1, Ordering::Relaxed);
        let mine = self.turn.now.lock().unwrap_or_else(|e| e.into_inner());
        self.turn.last.fetch_sub(1, Ordering::Relaxed);
        let done = self.ears.run(job, out);
        drop(mine);
        done
    }
    fn clear(&self, slot: u32) -> Result<(), Error> {
        self.ears.clear(slot)
    }
}

/// The hearing of one dictation, from its start to its end.
#[derive(Default)]
pub(crate) struct Hearing {
    state: Arc<Mutex<State>>,
    /// the languages and the words to expect that it was heard with
    hint: (Vec<String>, Vec<String>),
    thread: Option<std::thread::JoinHandle<()>>,
}

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn zero(job: Job) {
    if let Job::Transcribe { mut pcm, .. } = job {
        pcm.iter_mut().for_each(|s| *s = 0.0);
    }
}

/// Asks for one piece: its words, with their times in the whole recording. None: the engine was told to hurry.
fn ask(ears: &dyn Backend, pcm: Vec<f32>, from: usize, languages: &[String], context: &[String]) -> Result<Option<Vec<Event>>, Error> {
    let job = Job::Transcribe { pcm, languages: languages.to_vec(), context: context.to_vec() };
    let mut events = Vec::new();
    let ran = ears.run(&job, &mut |mut e| {
        if let Event::Segment { start, end, .. } = &mut e {
            *start += from as f32 / 16_000.0;
            *end += from as f32 / 16_000.0;
        }
        events.push(e);
        Flow::Go
    });
    // the samples are the person's: gone as soon as the model has had them
    zero(job);
    Ok((ran?.finish != Finish::Stopped).then_some(events))
}

impl Hearing {
    /// Begins to listen to `buf`; `heard` is given the words so far. It ends with `finish` or `over`, and by itself on a
    /// computer that is too slow for it.
    pub fn begin(buf: Arc<Mutex<AudioBuffer>>, engines: Arc<Mutex<Option<Arc<Engines>>>>, heard: Arc<Mutex<String>>, hint: (Vec<String>, Vec<String>), turn: Arc<Turn>) -> Hearing {
        let (languages, context) = hint.clone();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        // ends with the recording (`over`)
        let thread = std::thread::spawn(move || {
            let mut last: Piece = (0, 0);
            let mut sentences = Sentences::default();
            loop {
                std::thread::sleep(LOOK_EVERY);
                let engine = engines.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let mut s = lock(&shared);
                if s.over {
                    return;
                }
                let Some(engine) = engine else { continue };
                if turn.last.load(Ordering::Relaxed) > 0 {
                    continue;
                }
                // one that begins anew has all of a piece to do again each time: the pieces are short, and it is asked only where the
                // person stops
                let anew = engine.anew.as_ref().is_some_and(|a| a(&languages));
                if anew {
                    s.pauses.short();
                }
                let (piece, pcm, paused) = {
                    let b = buf.lock().unwrap_or_else(|e| e.into_inner());
                    let all = b.samples();
                    s.pauses.hear(all);
                    let whole = s.pauses.ended().iter().copied().find(|p| s.of(*p).is_none());
                    let now = s.pauses.speaking(all.len()).filter(|p| {
                        let new = p.1 - if last.0 == p.0 { last.1.min(p.1) } else { p.0 };
                        if s.pauses.paused() { *p != last } else { !anew && new >= EVERY }
                    });
                    // a long piece is asked for up to the last pause, where a sentence may have ended
                    let rested = s.pauses.rested().filter(|r| r.1 - r.0 > LONG && (r.0 != last.0 || r.1 > last.1));
                    let Some(piece) = whole.or(rested.filter(|_| now.is_some())).or(now) else { continue };
                    (piece, all[piece.0..piece.1].to_vec(), s.pauses.rested() == Some(piece))
                };
                s.asked = Some(piece);
                drop(s);
                last = piece;
                let mine = turn.now.lock().unwrap_or_else(|e| e.into_inner());
                {
                    let mut s = lock(&shared);
                    if s.unwanted {
                        s.asked = None;
                        zero(Job::Transcribe { pcm, languages: vec![], context: vec![] });
                        return;
                    }
                    s.running = true;
                }
                let begun = Instant::now();
                let got = ask(engine.ears.as_ref(), pcm, piece.0, &languages, &context);
                let most = if engine.warm.is_some() { PASS_MOST_ON } else { PASS_MOST };
                // the first pass of an engine in its own process may have waited for it to load
                let loading = engine.warm.is_some() && lock(&shared).heard.is_empty();
                let mut s = lock(&shared);
                (s.asked, s.running) = (None, false);
                drop(mine);
                match got {
                    Ok(Some(events)) => {
                        // a later answer takes the place of an earlier one of the same piece
                        s.heard.retain(|h| h.0.0 != piece.0);
                        s.after.clear();
                        match sentences.heard(piece, &events, paused) {
                            Some((whole, its, after)) if !s.over && s.pauses.end_at(whole.1) => {
                                s.heard.push((whole, its));
                                s.after = after;
                            }
                            _ => s.heard.push((piece, events)),
                        }
                    }
                    Ok(None) => continue,
                    Err(_) => return,
                }
                // one that begins anew is asked only where the person stops, and what is not wanted at the end is given up: a piece that
                // took long costs nothing after it
                if s.over || (!anew && begun.elapsed() > most && !loading) {
                    return;
                }
                *heard.lock().unwrap_or_else(|e| e.into_inner()) = s.text();
            }
        });
        Hearing { state, hint, thread: Some(thread) }
    }

    /// No more is listened to, and what the engine does now is given up.
    pub fn over(&self, ears: Option<&dyn Backend>) {
        end(&mut lock(&self.state), ears, &[]);
    }

    /// The recording has ended and `pcm` is all of it: an engine for its last pass, which is asked only for what was not
    /// heard yet.
    pub fn finish<'a>(mut self, ears: &dyn Backend, in_turn: &'a dyn Backend, pcm: &[f32]) -> Rest<'a> {
        let pieces = {
            let mut s = lock(&self.state);
            s.pauses.hear(pcm);
            let mut pieces = s.pauses.ended().to_vec();
            if let Some(last) = s.pauses.speaking(pcm.len()) {
                // an answer that is here, or on its way, may have all of it
                let near = s.asked.into_iter().chain(s.heard.iter().map(|h| h.0)).find(|p| s.pauses.has_all(*p));
                pieces.push(near.unwrap_or(last));
            }
            end(&mut s, Some(ears), &pieces);
            pieces
        };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let heard = std::mem::take(&mut lock(&self.state).heard);
        Rest { ears: in_turn, pieces, heard, hint: self.hint }
    }
}

fn end(s: &mut State, ears: Option<&dyn Backend>, wanted: &[Piece]) {
    s.over = true;
    if s.asked.is_none_or(|a| wanted.contains(&a)) {
        return;
    }
    if !s.running {
        // another recording's last pass may be what runs
        s.unwanted = true;
    } else if let Some(ears) = ears {
        ears.hurry();
    }
}

/// The engine for the end of a dictation: what was heard of it while it was spoken, and the engine itself for the rest.
pub(crate) struct Rest<'a> {
    ears: &'a dyn Backend,
    pieces: Vec<Piece>,
    heard: Vec<(Piece, Vec<Event>)>,
    hint: (Vec<String>, Vec<String>),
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
        let Job::Transcribe { pcm, languages, context } = job else { return self.ears.run(job, out) };
        // the person changed them meanwhile: what was heard without the change is heard again
        let same = (languages, context) == (&self.hint.0, &self.hint.1);
        let known = |p: &Piece| self.heard.iter().find(|h| same && h.0 == *p);
        // what was not heard and lies together is asked for as one: a Whisper takes as long for a short piece as for a long one
        let mut left: Vec<Piece> = Vec::new();
        for (i, p) in self.pieces.iter().enumerate() {
            match left.last_mut() {
                Some(l) if known(p).is_none() && known(&self.pieces[i - 1]).is_none() => l.1 = p.1,
                _ => left.push(*p),
            }
        }
        for p in &left {
            let events = match known(p) {
                Some(h) => h.1.clone(),
                None => ask(self.ears, pcm[p.0..p.1].to_vec(), p.0, languages, context)?.ok_or_else(|| Error::Engine("the engine gave up".into()))?,
            };
            for e in events {
                if out(e) == Flow::Stop {
                    return Ok(Done { usage: Usage::default(), finish: Finish::Stopped });
                }
            }
        }
        Ok(Done { usage: Usage::default(), finish: Finish::Stop })
    }
    fn clear(&self, slot: u32) -> Result<(), Error> {
        self.ears.clear(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<Event> {
        vec![Event::Segment { start: 0.0, end: 1.0, text: text.into(), lang: None }]
    }

    #[test]
    fn a_sentence_is_whole_when_the_person_paused_after_it_and_a_later_answer_still_ends_it_there() {
        let mut s = Sentences::default();
        assert!(s.heard((0, 10), &said("Come tomorrow."), true).is_none(), "it may go on");
        // it does, and it is another sentence: nothing is whole
        assert!(s.heard((0, 20), &said("Come tomorrow at"), false).is_none());
        assert!(s.heard((0, 30), &said("Come tomorrow at nine."), true).is_none());
        // the same words again are no more words
        assert!(s.heard((0, 31), &said("Come tomorrow at nine."), true).is_none());
        let (p, e, after) = s.heard((0, 40), &said("Come tomorrow at nine. Bring"), false).unwrap();
        assert_eq!((p, words(&e).as_str(), after.as_str()), ((0, 31), "Come tomorrow at nine.", "Bring"));
        // what was said without a pause after it is not cut
        assert!(s.heard((31, 50), &said("Bring the book."), false).is_none());
        assert!(s.heard((31, 60), &said("Bring the book. And"), false).is_none());
    }

    #[test]
    fn a_sentence_ends_with_its_mark_in_any_script_and_inside_quotes() {
        for whole in ["Yes.", "\"Is it?\"", "明天开会。", "«Oui !»"] {
            assert!(is_sentence(whole), "{whole}");
        }
        for not in ["and then", "one,", ""] {
            assert!(!is_sentence(not), "{not}");
        }
    }
}
