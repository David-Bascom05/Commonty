//! The hotkey's host (docs/design/dictation.md): what `commonty_voice::dictator` asks
//! of the app, over the device's recorder and saves, with the system's own part (the
//! app in front, typing, pasting) given by a `Platform`.
use super::*;
use commonty_voice::dictator::{Before, Host, Said, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::settings::Account;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};

/// Waits for the app's answer whether the field that had the keyboard is for a password; None: it gave none
pub(crate) type Asked = Box<dyn FnOnce() -> Option<bool> + Send>;

/// What is told of a text that was said into a password field and not typed
pub(crate) const SECRET: &str = "What you said into a password field was not typed to its end, and it is kept nowhere: say it again";

/// The same where the app took no text and did not say what its field is for
pub(crate) const UNSURE: &str = "That app did not take what you said to its end, and did not say whether that is a password field, so it is kept nowhere: say it again";

/// What is told of a recording that ended because a password field got the keyboard
pub(crate) const GUARDED: &str = "Dictation stopped: a password field has the keyboard, so nothing is typed, and what you said is kept nowhere";

/// What a system supplies.
pub(crate) trait Platform {
    /// The app that has the keyboard; None where the system does not say
    fn active_app(&mut self) -> Option<String>;
    /// Whether Ctrl, Alt, Shift or Super is held down now
    fn keys_held(&mut self) -> bool;
    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError>;
    fn paste_text(&mut self, text: &str) -> Result<(), String>;
    /// Why nothing can be typed where the keyboard is now: then nothing is recorded either
    fn refuses(&mut self) -> Option<String> {
        None
    }
    /// Asks whether the field with the keyboard is for a password; None where the system does not say
    fn secret(&mut self) -> Option<Asked> {
        None
    }
    /// Says at once whether a password field has the keyboard now, so that it can be asked all the time while a recording goes on; None
    /// where a system has no such thing
    fn guard(&self) -> Option<fn() -> bool> {
        None
    }
    /// A system that cannot say which app has the keyboard: what is said is typed as heard,
    /// never cleaned up by a model
    fn as_heard(&self) -> bool {
        false
    }
    /// As `Host::typed` and `Host::before`; no answer where the system cannot say what was pressed since
    fn typed(&mut self, _text: &str, _stop: bool) {}
    fn before(&mut self) -> Option<Before> {
        None
    }
    /// As `Host::take_back` and `Host::names_all`
    fn take_back(&mut self, _n: usize) -> Result<(), TypeError> {
        Err(TypeError::Unsuitable)
    }
    fn names_all(&self) -> bool {
        true
    }
    /// A dictation has begun whose text will be typed (`Typist::begun`), or none is left to type
    fn ready(&mut self, _soon: bool) {}
}

enum Work {
    // for a keyboard that is open only during a dictation: GNOME's before 48
    #[cfg(target_os = "linux")]
    Begun,
    #[cfg(target_os = "linux")]
    Over,
    Said(Said, Box<Spoken>),
}

/// The thread that works recordings out and types them, one after the other in the order they were spoken. The shortcut's own thread
/// never waits for it: the next press opens the microphone at once. It ends when this is dropped.
pub(crate) struct Typist {
    to: Sender<Work>,
    left: Arc<AtomicUsize>,
}

/// What the thread has to do.
pub(crate) struct Queue {
    from: Receiver<Work>,
    left: Arc<AtomicUsize>,
    id: String,
}

impl Typist {
    /// `body` makes the system's own part and gives it to `Queue::type_all`.
    pub fn new(sitting: &Sitting, id: &str, body: impl FnOnce(&Sitting, Queue) + Send + 'static) -> Typist {
        let (to, from) = channel();
        let left = Arc::new(AtomicUsize::new(0));
        let queue = Queue { from, left: left.clone(), id: id.to_string() };
        sitting.device().behind(APP, move |sitting| body(sitting, queue));
        Typist { to, left }
    }

    /// A dictation has begun: each is followed by its recording, or by `over`.
    #[cfg(target_os = "linux")]
    pub fn begun(&self) {
        let _ = self.to.send(Work::Begun);
    }

    /// It was ended by something else, and nothing of it is typed.
    #[cfg(target_os = "linux")]
    pub fn over(&self) {
        let _ = self.to.send(Work::Over);
    }

    /// Whether something is still worked out or typed.
    #[cfg(target_os = "linux")]
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::SeqCst) > 0
    }

    fn said(&self, said: Said, spoken: Spoken) {
        self.left.fetch_add(1, Ordering::SeqCst);
        if self.to.send(Work::Said(said, Box::new(spoken))).is_err() {
            self.left.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Queue {
    pub fn type_all(self, sitting: &Sitting, platform: &mut impl Platform) {
        let mut begun = 0usize;
        loop {
            let work = match self.from.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(w) => w,
                Err(RecvTimeoutError::Timeout) => {
                    platform.before();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match work {
                #[cfg(target_os = "linux")]
                Work::Begun => {
                    begun += 1;
                    platform.ready(true);
                    continue;
                }
                #[cfg(target_os = "linux")]
                Work::Over => {}
                Work::Said(said, spoken) => {
                    said.deliver(&mut Hosted { sitting, id: &self.id, platform, typist: None, spoken: Some(*spoken), secret: false, later: None, scratches: false, stop: false });
                    self.left.fetch_sub(1, Ordering::SeqCst);
                }
            }
            begun = begun.saturating_sub(1);
            if begun == 0 {
                platform.ready(false);
            }
        }
    }
}

pub(crate) struct Hosted<'a, P: Platform> {
    /// The one its recordings begin in: nothing is typed in another
    pub sitting: &'a Sitting,
    pub id: &'a str,
    pub platform: &'a mut P,
    /// who works out and types what is said; None: whoever ends the recording
    pub typist: Option<&'a Typist>,
    /// the recording to work out, where it has ended already
    pub spoken: Option<Spoken>,
    /// what is being typed was said into a password field: it is kept nowhere
    pub secret: bool,
    /// what is kept of it unless the app refuses the text
    pub later: Option<Later>,
    /// nothing was said but "scratch that"
    pub scratches: bool,
    /// the tone left out the full stop at the text's end
    pub stop: bool,
}

impl<P: Platform> Drop for Hosted<'_, P> {
    fn drop(&mut self) {
        self.keep_later();
    }
}

impl<P: Platform> Hosted<'_, P> {
    fn with_api<R>(&self, f: impl FnOnce(&Api) -> R) -> R {
        let own = Own::new(self.sitting.device());
        let api = Api { files: &own, now: now(), sure: sure(self.sitting.device()), device: self.id, mac: cfg!(target_os = "macos") };
        f(&api)
    }
}

impl<P: Platform> Hosted<'_, P> {
    fn keep_later(&mut self) {
        if let Some(l) = self.later.take() {
            self.with_api(|a| keep_now(self.sitting.device(), a, self.id, l));
        }
    }

    fn still(&self) -> Result<(), String> {
        if working(self.sitting) { Ok(()) } else { Err("Commonty was locked, or Dictation turned off, so nothing was typed: what you said is in your history".into()) }
    }
}

impl<P: Platform> Host for Hosted<'_, P> {
    fn account(&self) -> Result<Account, String> {
        self.with_api(|a| a.current()).map(|c| c.0)
    }

    fn microphone(&self) -> Option<String> {
        self.with_api(|a| a.current()).ok().and_then(|c| c.1.microphone)
    }

    fn active_app(&mut self) -> Option<String> {
        self.platform.active_app()
    }

    fn start(&mut self, microphone: Option<&str>) -> Result<u64, String> {
        can_hear(self.sitting.device())?;
        if let Some(why) = self.platform.refuses() {
            return Err(why);
        }
        let run = self.with_api(|a| begin_recording(self.sitting.device(), a, Kind::Dictation, microphone))?;
        if let Some(now) = self.platform.guard() {
            let _ = self.sitting.memory(|l: &mut Live| l.guard = Some((run, now)));
        }
        // the microphone does not wait for the answer
        if let Some(asked) = self.platform.secret() {
            let _ = self.sitting.memory(|l: &mut Live| l.secret = Some((run, asked)));
        }
        Ok(run)
    }

    fn recording(&self, run: u64) -> bool {
        // each sitting counts its recordings from one
        self.sitting.now() && recorder(self.sitting.device()).is_ok_and(|r| r.goes_on(run))
    }

    fn finish(&mut self, run: u64, app: Option<&str>) -> Result<String, String> {
        let as_heard = self.platform.as_heard();
        let ended = self.spoken.take();
        // and where it is about to be typed
        let here = self.platform.secret();
        let (done, later) = self.with_api(|a| {
            let mut spoken = ended.map_or_else(|| end_recording(self.sitting.device(), a, self.id, as_heard, Take::Run(run)), Ok)?;
            spoken.secret.extend(here);
            spoken.to_type = true;
            work_out(self.sitting.device(), a, self.id, app, spoken)
        })?;
        self.secret = done["secret"] == true;
        self.later = later;
        self.stop = done["stop"] == true;
        self.scratches = done["raw"].as_str().is_some_and(commonty_voice::spoken::only_scratches);
        // locked or turned off while the engine was at it: what was said is in history, and nothing is typed any more
        if let Err(e) = self.still() {
            self.keep_later();
            return Err(if self.secret { SECRET.into() } else { e });
        }
        Ok(done["text"].as_str().unwrap_or("").to_string())
    }

    fn hand_over(&mut self, said: Said) {
        let Some(typist) = self.typist else { return said.deliver(self) };
        let as_heard = self.platform.as_heard();
        match self.with_api(|a| end_recording(self.sitting.device(), a, self.id, as_heard, Take::Run(said.run))) {
            Ok(spoken) => typist.said(said, spoken),
            Err(e) => self.note(&e),
        }
    }

    fn typed(&mut self, text: &str, stop: bool) {
        self.platform.typed(text, stop);
    }

    fn before(&mut self) -> Option<Before> {
        self.platform.before()
    }

    fn take_back(&mut self, n: usize) -> Result<(), TypeError> {
        self.still().map_err(TypeError::Refused)?;
        self.platform.take_back(n)
    }

    fn scratches(&self) -> bool {
        self.scratches
    }

    fn stop_left_out(&self) -> bool {
        self.stop
    }

    fn names_all(&self) -> bool {
        self.platform.names_all()
    }

    fn talking(&self) -> bool {
        recorder(self.sitting.device()).is_ok_and(|r| r.recording().is_some_and(|r| r.0 == Kind::Dictation))
    }

    fn keys_held(&mut self) -> bool {
        self.platform.keys_held()
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        self.still().map_err(TypeError::Refused)?;
        self.platform.type_text(text, mode).map_err(|e| match e {
            TypeError::Refused(_) if self.later.take().is_some() => TypeError::Refused(UNSURE.into()),
            e => e,
        })
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        self.still()?;
        self.platform.paste_text(text)
    }

    fn note(&mut self, what: &str) {
        // told in the window (the Record page, Settings beside the shortcut), not only logged
        notice(self.sitting.device(), if self.secret { SECRET } else { what }.to_string());
    }
}
