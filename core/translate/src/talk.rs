//! One talk: a thread listens, another translates, so that a slow translation
//! never keeps words from being heard. Between them only the newest words of
//! a line are worth translating.

use crate::audio::RATE;
use crate::commit::Committer;
use crate::engine::{Begin, Models, Shared, Translator};
use crate::listen::{Follower, Phrase, Recogniser};
use crate::{Error, Event, Lang, Talk, Tongue};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

/// Sound heard at once. The listener writes every 480 ms, and what completes
/// a piece for it waits here this long at most
const STEP: usize = RATE * 80 / 1000;
/// Sound that may wait
const ROOM: usize = RATE * 30;
/// Late enough to say so, and near enough to say it is over
const BEHIND: Duration = Duration::from_secs(4);
const CAUGHT_UP: Duration = Duration::from_secs(2);

/// The microphone's side
pub struct Sound {
    held: Mutex<Held>,
    more: Condvar,
}

struct Held {
    pcm: Vec<i16>,
    /// when the first of `pcm` was fed
    since: Option<Instant>,
    lost: usize,
    muted: bool,
    over: bool,
}

impl Sound {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn feed(&self, pcm: &[i16]) {
        let mut h = self.held();
        if h.muted || h.over || pcm.is_empty() {
            return;
        }
        let room = pcm.len().min(ROOM - h.pcm.len());
        h.pcm.extend_from_slice(&pcm[..room]);
        h.lost += pcm.len() - room;
        h.since.get_or_insert_with(Instant::now);
        self.more.notify_one();
    }

    pub fn mute(&self, on: bool) {
        self.held().muted = on;
    }

    /// Nothing more is coming
    pub fn close(&self) {
        self.held().over = true;
        self.more.notify_one();
    }

    /// Nobody will hear what is still here
    fn abandon(&self) {
        let mut h = self.held();
        h.pcm.zeroize();
        h.over = true;
        self.more.notify_one();
    }

    /// Moves the next step's sound into `to`: when it was fed, how much was
    /// lost before it, and whether it is the last
    fn take(&self, to: &mut Vec<i16>) -> (Instant, usize, bool) {
        let mut h = self.held();
        while h.pcm.len() < STEP && !h.over {
            h = self.more.wait(h).unwrap_or_else(PoisonError::into_inner);
        }
        let n = h.pcm.len().min(STEP);
        to.extend_from_slice(&h.pcm[..n]);
        let fed = h.since.unwrap_or_else(Instant::now);
        let left = h.pcm.len() - n;
        h.pcm.copy_within(n.., 0);
        h.pcm[left..].zeroize();
        h.pcm.truncate(left);
        // sound comes as fast as it is spoken, and what is here has come
        h.since = (left > 0).then(|| (fed + Duration::from_millis((n * 1000 / RATE) as u64)).min(Instant::now()));
        (fed, std::mem::take(&mut h.lost), h.over && left == 0)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.pcm.zeroize();
    }
}

#[derive(Default)]
struct Waiting {
    phrases: VecDeque<(Phrase, Instant)>,
    lost: usize,
    noisy: bool,
    written: VecDeque<Piece>,
    /// nobody translates any more
    done: bool,
    over: Option<Result<(), Error>>,
    /// the talk was abandoned: nothing more is translated or said of it
    dropped: bool,
}

type Phrases = Arc<(Mutex<Waiting>, Condvar)>;

fn lock(phrases: &Phrases) -> MutexGuard<'_, Waiting> {
    phrases.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Running {
    pub sound: Arc<Sound>,
    phrases: Phrases,
}

/// A piece of written text to translate between a talk's own
struct Piece {
    to: &'static Tongue,
    text: String,
    wanted: Arc<AtomicBool>,
    answers: Sender<Answer>,
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

pub enum Answer {
    /// a beginning of it, while the rest is made
    Made(Zeroizing<String>),
    Whole(Result<String, Error>),
}

/// A model lent to one of the talk's two threads. It goes back when that is
/// done with it, and when the thread never began; `None`, when it broke
struct Lent<T> {
    model: Option<T>,
    back: fn(&Shared, Option<T>),
    to: Arc<Shared>,
}

impl<T> Lent<T> {
    fn work(mut self, f: impl FnOnce(T) -> Result<T, Error>) {
        self.model = self.model.take().and_then(|m| f(m).ok());
    }
}

impl<T> Drop for Lent<T> {
    fn drop(&mut self) {
        (self.back)(&self.to, self.model.take());
    }
}

/// The talk's two halves, not yet begun
pub struct Halves {
    ears: Box<dyn FnOnce() + Send>,
    mouth: Box<dyn FnOnce() + Send>,
}

impl Halves {
    /// Whether both began. One that did not gives its model back
    pub fn begin(self, begin: Begin) -> bool {
        begin(self.ears) && begin(self.mouth)
    }
}

impl Running {
    pub fn new(models: Models, talk: Talk, shared: &Arc<Shared>) -> (Running, Halves, Receiver<Event>) {
        // the room for all of it from the start, so it never moves in memory and leaves a copy
        let held = Held { pcm: Vec::with_capacity(ROOM), since: None, lost: 0, muted: false, over: false };
        let sound = Arc::new(Sound { held: Mutex::new(held), more: Condvar::new() });
        let phrases = Phrases::default();
        let (events, receiver) = channel();
        let (s, p) = (sound.clone(), phrases.clone());
        let kept = phrases.clone();
        let lent = Lent { model: Some(models.recogniser), back: Shared::heard, to: shared.clone() };
        let ears = Box::new(move || {
            lent.work(|recogniser| {
                let heard = caught(|| listen(&s, &p, recogniser));
                lock(&p).over = Some(heard.as_ref().map(|_| ()).map_err(Clone::clone));
                p.1.notify_one();
                heard
            });
        });
        let s = sound.clone();
        // only this thread sends events, so the order holds and `Failed` is the last
        let lent = Lent { model: Some(models.translator), back: Shared::translated, to: shared.clone() };
        let mouth = Box::new(move || {
            lent.work(|translator| {
                let said = caught(|| translate(&phrases, &events, translator, talk));
                {
                    let mut w = lock(&phrases);
                    w.done = true;
                    w.written.clear();
                }
                if let Err(error) = &said {
                    s.abandon();
                    say(&phrases, &events, Event::Failed { error: error.clone(), say: error.to_string() });
                }
                said
            });
        });
        (Running { sound, phrases: kept }, Halves { ears, mouth }, receiver)
    }

    /// A written piece is translated next; its answers end without a `Whole`
    /// if the talk ends first. None, if it has already
    pub fn ask(&self, to: &'static Tongue, text: &str) -> Option<(Arc<AtomicBool>, Receiver<Answer>)> {
        let mut w = lock(&self.phrases);
        if w.done || w.dropped {
            return None;
        }
        let (answers, receiver) = channel();
        let wanted = Arc::new(AtomicBool::new(true));
        w.written.push_back(Piece { to, text: text.into(), wanted: wanted.clone(), answers });
        self.phrases.1.notify_one();
        Some((wanted, receiver))
    }

    /// What waits to be heard or translated is dropped, and no event is sent
    /// after this returns. Returns at once
    pub fn abandon(&self) {
        {
            let mut w = lock(&self.phrases);
            w.dropped = true;
            w.phrases.clear();
            w.written.clear();
            self.phrases.1.notify_one();
        }
        self.sound.abandon();
    }
}

/// A panic is an error like any other: the other thread must not wait for
/// this one, and the person must be told
pub(crate) fn caught<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|p| {
        let detail = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(ToString::to_string));
        Err(Error::Broke { detail: detail.unwrap_or_default() })
    })
}

fn listen(
    sound: &Sound,
    phrases: &Phrases,
    recogniser: Box<dyn Recogniser>,
) -> Result<Box<dyn Recogniser>, Error> {
    let mut follower = Follower::new(recogniser);
    let mut pcm = Vec::with_capacity(STEP);
    loop {
        let (fed, lost, end) = sound.take(&mut pcm);
        if lost > 0 {
            lock(phrases).lost += lost;
        }
        let heard = follower.hear(&mut pcm, end);
        pcm.zeroize();
        for phrase in heard? {
            let mut w = lock(phrases);
            w.noisy = follower.noisy();
            if w.phrases.back().is_some_and(|(p, _)| p.line == phrase.line) {
                w.phrases.pop_back();
            }
            w.phrases.push_back((phrase, fed));
            phrases.1.notify_one();
        }
        if end {
            return Ok(follower.into_recogniser());
        }
    }
}

// under the lock `abandon` takes, so nothing is sent after it
fn say(phrases: &Phrases, events: &Sender<Event>, event: Event) {
    let w = lock(phrases);
    if !w.dropped {
        // nobody reading any more is no error: the talk goes on until `stop`
        let _ = events.send(event);
    }
}

fn translate(phrases: &Phrases, events: &Sender<Event>, mut translator: Box<dyn Translator>, talk: Talk) -> Result<Box<dyn Translator>, Error> {
    let send = |e| say(phrases, events, e);
    let mut line = Line::default();
    let mut behind = false;
    let mut noisy = false;
    loop {
        let ((phrase, fed), lost, loud) = {
            let mut w = lock(phrases);
            loop {
                if w.dropped {
                    return Ok(translator);
                }
                // somebody typed it, and waits for it to be read
                if let Some(piece) = w.written.pop_front() {
                    drop(w);
                    write(&mut *translator, &piece)?;
                    w = lock(phrases);
                    continue;
                }
                if let Some(next) = w.phrases.pop_front() {
                    break (next, std::mem::take(&mut w.lost), w.noisy);
                }
                match &w.over {
                    Some(Ok(())) => return Ok(translator),
                    Some(Err(e)) => return Err(e.clone()),
                    None => {}
                }
                w = phrases.1.wait(w).unwrap_or_else(PoisonError::into_inner);
            }
        };
        if loud != noisy {
            noisy = loud;
            send(Event::Noisy { on: noisy });
        }
        let n = phrase.line;
        // a line's language is that of its first words worth translating, or
        // half a translation would be in the wrong one
        let lang = *line.lang.get_or_insert(phrase.lang);
        send(Event::Heard { line: n, lang, solid: phrase.text.clone(), open: String::new() });
        if !(talk.listen_only && lang == talk.mine) {
            let to = if lang == talk.mine { talk.theirs } else { talk.mine };
            let before = line.committer.committed();
            let mut had = before.len();
            let since = *line.since.get_or_insert(fed);
            let mut tell = |line: &mut Line, made: &str, whole: bool| {
                let solid = line.committer.committed();
                let new = solid.len() > had;
                if new {
                    had = solid.len();
                    line.since = None;
                }
                if new || whole {
                    let open = made.strip_prefix(&solid).unwrap_or_default().to_string();
                    let after_ms = if new { since.elapsed().as_millis() as u64 } else { 0 };
                    send(Event::Translated { line: n, lang: to, solid, open, after_ms, whole });
                }
            };
            // what is final already does not wait for the rest to be made
            let made = translator.translate(lang, to, &phrase.text, &before, phrase.last, &mut |made| {
                line.committer.begin(made, phrase.last);
                tell(&mut line, made, false);
                true
            })?;
            line.committer.offer(&made, phrase.last);
            tell(&mut line, &made, true);
        }
        if line.committer.committed().is_empty() {
            line.lang = None; // nothing is written yet: the next words may still say otherwise
        }
        if phrase.last {
            send(Event::Done { line: n });
            line = Line::default();
        }
        let late = fed.elapsed();
        if late > BEHIND || (behind && late < CAUGHT_UP) || lost > 0 {
            behind = late > BEHIND;
            send(Event::Behind { ms: if behind { late.as_millis() as u64 } else { 0 }, lost_ms: (lost * 1000 / RATE) as u64 });
        }
    }
}

fn write(translator: &mut dyn Translator, piece: &Piece) -> Result<(), Error> {
    let written = translator.write(piece.to, &piece.text, &mut |made| {
        let _ = piece.answers.send(Answer::Made(Zeroizing::new(made.into())));
        piece.wanted.load(Ordering::Relaxed)
    });
    let broke = written.as_ref().err().cloned();
    let _ = piece.answers.send(Answer::Whole(written));
    broke.map_or(Ok(()), Err)
}

#[derive(Default)]
struct Line {
    lang: Option<Lang>,
    committer: Committer,
    /// when the first sound not yet in solid words was fed
    since: Option<Instant>,
}
