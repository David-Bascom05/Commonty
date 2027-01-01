//! Commands on the text selected in another app (docs/design/dictation.md, Commands on selected text). The second shortcut, held: the
//! selected text is read, and what is said meanwhile is recognised, typed nowhere and kept in no history. Then the window comes forward
//! with both; its page asks whoever answers as Monty (app/tauri/src/rewrite.rs), shows the answer, and asks here to write it over the
//! words, which are still selected in that app, or to bring the old ones back.
use super::host::Platform;
use super::*;
use commonty_voice::dictator::{Dictator, Edge, Host, Said, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::rewrite;
use commonty_voice::select::{self, May, Unread};
use commonty_voice::settings::Account;
use commonty_voice::vocab::{Vocabulary, Word};
use std::time::{Duration, Instant};

/// What is told where a text was being taken back and the keyboard went to another field or window
#[cfg(target_os = "linux")]
pub(crate) const MOVED_ON: &str = "Not all was taken back: the keyboard moved to another field";

/// How long another app has to show what was done in it
const SHOWS: Duration = Duration::from_millis(1500);

/// The app with the keyboard, as a system knows it.
pub(crate) trait There: Platform {
    /// Whether the selected text is known to be of the app that is in front. If not, the page names no app, and nothing is sent before
    /// the person has seen it
    fn of_front(&self) -> bool {
        true
    }
    fn window(&mut self) -> Option<u64>;
    fn selected(&mut self) -> Result<String, Unread>;
    /// Gives that window the keyboard again; whether it has it
    fn go_to(&mut self, window: u64) -> bool;
    /// Writes over what is selected; never by pressing letters in a place that is not known to take text, where one may archive or
    /// delete. An error: nothing was written, or not all
    fn put(&mut self, text: &str) -> Result<(), String>;
    /// Selects so many characters back from the cursor
    fn select_back(&mut self, n: usize) -> Result<(), TypeError>;
    /// The cursor to the end of what is selected
    fn let_go(&mut self);
}

/// Another app's text, and what was said of it.
#[derive(Clone, Default)]
pub(crate) struct Taken {
    id: u64,
    app: Option<String>,
    window: u64,
    text: String,
    say: String,
    /// whether it may be sent before the person has seen it here
    send: bool,
    /// nothing was taken
    why: Option<String>,
    /// what stands there now in its place
    written: Option<String>,
    /// where no window can be come back to (Wayland): the key that does it when the person presses it there
    key: Option<String>,
    /// what that key does next
    armed: Option<Armed>,
    /// what became of it, for the page: why nothing was written, or that a line break was left out
    told: Option<String>,
    /// it was not written, or perhaps not: the page offers to copy it
    copy: bool,
}

// only GNOME has a key that waits (`pressed`)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone)]
pub(crate) enum Armed {
    Write(String),
    Back,
}

type Read = Arc<std::sync::Mutex<Option<Result<(u64, May, String), String>>>>;

/// The second shortcut's part of a recording.
pub(crate) struct Asks<'a, T> {
    pub sitting: &'a Sitting,
    pub id: &'a str,
    pub there: &'a mut T,
    /// makes one for another thread: an app may take its time to say what is selected in it, and the shortcut's thread waits for nobody
    pub make: fn(&Sitting) -> Option<Box<dyn There + '_>>,
    /// what was selected as the recording began
    pub read: &'a mut Read,
}

fn accounts(sitting: &Sitting, id: &str) -> Result<commonty_voice::settings::Account, String> {
    let own = Own::new(sitting.device());
    Api { files: &own, now: now(), sure: None, device: id, mac: cfg!(target_os = "macos") }.current().map(|c| c.0)
}

// a command is one of a few: the recogniser is told them before the person's own words (Qwen3-ASR; Whisper is told none)
fn expect(vocab: &mut Vocabulary) {
    vocab.words.extend(rewrite::EXPECTED.map(|t| Word { text: t.into(), edited: u64::MAX, deleted: false }));
}

fn key_of(l: &Live) -> Option<String> {
    #[cfg(target_os = "linux")]
    return l.own_command.clone();
    #[cfg(not(target_os = "linux"))]
    {
        let _ = l;
        None
    }
}

/// Keeps it for the page, and brings the window forward
fn show(sitting: &Sitting, make: impl FnOnce(u64) -> Taken) {
    let shown = sitting.memory(|l: &mut Live| {
        l.takes += 1;
        l.taken = Some(Taken { key: key_of(l), ..make(l.takes) });
    });
    if let (Some(()), Some(front)) = (shown, FRONT.get()) {
        front(true);
    }
}

fn nothing(sitting: &Sitting, app: Option<String>, why: String) {
    show(sitting, |id| Taken { id, app, why: Some(why), ..Taken::default() });
}

fn read_there(there: &mut dyn There, account: &Account, app: Option<&str>) -> Result<(u64, May, String), String> {
    let may = select::allowed(account, app);
    if may == May::No {
        return Err("Text is not taken from that app".into());
    }
    let window = there.window().ok_or("No window has the keyboard")?;
    let text = there.selected().map_err(|e| e.to_string())?;
    Ok((window, if there.of_front() { may } else { May::Show }, text))
}

/// What the shortcut is to be; Err: why it cannot be held
pub(crate) fn chord(settings: &commonty_voice::settings::Device) -> Result<Option<String>, String> {
    let (own, other) = (settings.command_hotkey.trim(), settings.hotkey.trim());
    if own.is_empty() {
        return Ok(None);
    }
    match (commonty_voice::keys::parse(own), commonty_voice::keys::parse(other)) {
        (Err(_), _) => Err(format!("{own} is not a shortcut")),
        (Ok(a), Ok(b)) if a == b => Err(format!("{own} is the shortcut for dictating already")),
        _ => Ok(Some(own.to_string())),
    }
}

impl<T: There> Host for Asks<'_, T> {
    fn account(&self) -> Result<Account, String> {
        accounts(self.sitting, self.id)
    }

    fn microphone(&self) -> Option<String> {
        let own = Own::new(self.sitting.device());
        Api { files: &own, now: now(), sure: None, device: self.id, mac: cfg!(target_os = "macos") }.current().ok().and_then(|c| c.1.microphone)
    }

    fn active_app(&mut self) -> Option<String> {
        self.there.active_app()
    }

    fn start(&mut self, microphone: Option<&str>) -> Result<u64, String> {
        let device = self.sitting.device();
        can_hear(device)?;
        let own = Own::new(device);
        let run = begin_recording(device, &Api { files: &own, now: now(), sure: sure(device), device: self.id, mac: cfg!(target_os = "macos") }, Kind::Dictation, microphone)?;
        // the same words as its end is told, or what is heard while it is spoken would be worked out again
        let with = self.sitting.memory(|l: &mut Live| {
            l.asks = Some(run);
            l.with.clone()
        });
        if let Some((_, settings, mut vocab)) = with.flatten() {
            expect(&mut vocab);
            recorder(device)?.hint(settings.languages, vocab.context(400));
        }
        *self.read = Read::default();
        let (read, make, id, app) = (self.read.clone(), self.make, self.id.to_string(), self.there.active_app());
        device.behind(APP, move |sitting| {
            let got = accounts(sitting, &id).and_then(|a| {
                let mut there = make(sitting).ok_or("The app with the keyboard cannot be asked")?;
                read_there(there.as_mut(), &a, app.as_deref())
            });
            // there is nothing to say a command of
            if let Err(why) = &got {
                if let Ok(rec) = recorder(sitting.device()) {
                    rec.cancel_run(run);
                }
                nothing(sitting, app, why.clone());
            }
            *read.lock().unwrap_or_else(|e| e.into_inner()) = Some(got);
        });
        Ok(run)
    }

    fn recording(&self, run: u64) -> bool {
        recorder(self.sitting.device()).is_ok_and(|r| r.goes_on(run))
    }

    fn hand_over(&mut self, said: Said) {
        let device = self.sitting.device();
        let own = Own::new(device);
        let api = Api { files: &own, now: now(), sure: sure(device), device: self.id, mac: cfg!(target_os = "macos") };
        let mut spoken = match end_recording(device, &api, self.id, true, Take::Talk(said.run)) {
            Ok(s) => s,
            Err(e) => return self.note(&e),
        };
        expect(&mut spoken.with.2);
        let (read, id, app) = (self.read.clone(), self.id.to_string(), said.app.clone().filter(|_| self.there.of_front()));
        device.behind(APP, move |sitting| {
            let device = sitting.device();
            let own = Own::new(device);
            let api = Api { files: &own, now: now(), sure: sure(device), device: &id, mac: cfg!(target_os = "macos") };
            let heard = work_out(device, &api, &id, said.app.as_deref(), spoken).map(|done| done.0);
            // it was asked for as the recording began, and answers or gives up within a second or two
            let got = loop {
                if let Some(g) = read.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    break g;
                }
                if !working(sitting) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            // said already
            let Ok((window, may, text)) = got else { return };
            if !working(sitting) {
                return;
            }
            match heard {
                Ok(v) => {
                    let say = v["text"].as_str().unwrap_or("").to_string();
                    show(sitting, |id| Taken { id, app, window, text, say, send: may == May::Send, ..Taken::default() });
                }
                Err(e) => nothing(sitting, app, e),
            }
        });
    }

    // nothing said to this shortcut is typed or kept
    fn finish(&mut self, _: u64, _: Option<&str>) -> Result<String, String> {
        Err("a command is not typed".into())
    }

    fn keys_held(&mut self) -> bool {
        false
    }

    fn type_text(&mut self, _: &str, _: Mode) -> Result<(), TypeError> {
        Ok(())
    }

    fn paste_text(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn note(&mut self, what: &str) {
        // not while a dictation goes on: its text is for the window that is in front
        let busy = recorder(self.sitting.device()).is_ok_and(|r| r.recording().is_some());
        if busy { notice(self.sitting.device(), what.to_string()) } else { nothing(self.sitting, None, what.to_string()) }
    }
}

/// The second shortcut's state between its presses.
#[derive(Default)]
pub(crate) struct Commands {
    pub dictator: Dictator,
    pub read: Read,
}

impl Commands {
    pub fn edge<T: There>(&mut self, sitting: &Sitting, id: &str, there: &mut T, make: fn(&Sitting) -> Option<Box<dyn There + '_>>, edge: Edge) {
        self.dictator.edge(&mut Asks { sitting, id, there, make, read: &mut self.read }, edge);
    }
}

/// For the page: what was taken last
pub(crate) fn taken(sitting: &Sitting) -> Value {
    let t = sitting.memory(|l: &mut Live| l.taken.clone()).flatten();
    t.map_or(Value::Null, |t| json!({ "id": t.id, "app": t.app, "text": t.text, "say": t.say, "send": t.send, "why": t.why, "written": t.written.is_some(), "key": t.key, "told": t.told, "copy": t.copy, "armed": t.armed.is_some() }))
}

/// What the key does the next time it is pressed: `then` is the text to write over the words, or "back"; else what it always does
pub(crate) fn arm(sitting: &Sitting, id: u64, then: &Value) -> Result<Value, String> {
    let t = this(sitting, id)?;
    let armed = match (then["text"].as_str(), then == "back") {
        (Some(text), _) => Some(Armed::Write(text.into())),
        (_, true) if t.written.is_some() => {
            undoable(&accounts(sitting, &device_id(sitting.device())?)?, &t)?;
            Some(Armed::Back)
        }
        _ => None,
    };
    let _ = sitting.memory(|l: &mut Live| if let Some(t) = l.taken.as_mut().filter(|t| t.id == id) { (t.armed, t.told, t.copy) = (armed, None, false) });
    Ok(json!({}))
}

/// The key was pressed in the other app. None: it is to be what it always is, for nothing waits to be written, or other words are
/// selected now. Else what went wrong
#[cfg(target_os = "linux")]
pub(crate) fn pressed(sitting: &Sitting, there: &mut dyn There, id: &str) -> Option<Result<(), String>> {
    let t = sitting.memory(|l: &mut Live| l.taken.clone()).flatten()?;
    let done = match t.armed? {
        Armed::Write(_) if !there.selected().is_ok_and(|s| same(&s, &t.text)) => return None,
        Armed::Write(text) => accounts(sitting, id).and_then(|a| write(sitting, there, &a, t.id, &text)),
        Armed::Back => accounts(sitting, id).and_then(|a| write_back(sitting, there, &a, t.id)),
    };
    let told = match &done {
        Err(why) => Some(why.clone()),
        Ok(r) => r["told"].as_str().map(String::from),
    };
    let copy = done.as_ref().map_or(true, |r| r["stays"] == true);
    let _ = sitting.memory(|l: &mut Live| if let Some(n) = l.taken.as_mut().filter(|n| n.id == t.id) { (n.armed, n.told, n.copy) = (None, told, copy) });
    Some(done.map(drop))
}

/// What the page says of a text whose line breaks were left out
pub(crate) const ONE_LINE: &str = "Written on one line: a line break could send it there";

fn this(sitting: &Sitting, id: u64) -> Result<Taken, String> {
    sitting.memory(|l: &mut Live| l.taken.clone()).flatten().filter(|t| t.id == id && t.why.is_none()).ok_or_else(|| "That text is not here any more".into())
}

pub(crate) fn leave(sitting: &Sitting, id: u64) {
    let _ = sitting.memory(|l: &mut Live| l.taken.take_if(|t| t.id == id));
}

/// Line ends as each system gives them
fn same(a: &str, b: &str) -> bool {
    let lines = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    lines(a) == lines(b)
}

/// Back in the window it was taken from, with no key held and the same app in front
fn back(there: &mut dyn There, t: &Taken) -> Result<(), String> {
    if !there.go_to(t.window) {
        return Err("The window the text came from did not come back".into());
    }
    let until = Instant::now() + SHOWS;
    while there.keys_held() {
        if Instant::now() > until {
            return Err("Ctrl, Alt, Shift or Super is held down, so nothing was changed".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if there.of_front() && there.active_app() != t.app {
        return Err("Another app is in front now, so nothing was changed".into());
    }
    Ok(())
}

/// Whether the words, or some of them, still seem to be selected there a moment after something was put in their place: then they may
/// only be readable there. Not certain: some apps go on saying what was selected last
fn stays(there: &mut dyn There, words: &str) -> bool {
    let until = Instant::now() + Duration::from_millis(400);
    while there.selected().is_ok_and(|s| same(&s, words)) {
        if Instant::now() > until {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

const NO_LINES: &str = "The old text has line breaks, and one could send it there, so nothing was changed. Copy it instead";

const STAYS: &str = "If nothing changed there, that text can only be read: copy the answer instead";

/// Writes `text` over the words it was taken for, if they are still what is selected there. `Ok`: what the page says of it
pub(crate) fn write(sitting: &Sitting, there: &mut dyn There, account: &Account, id: u64, text: &str) -> Result<Value, String> {
    let t = this(sitting, id)?;
    if select::allowed(account, t.app.as_deref()) == May::No {
        return Err("Dictation is off in that app".into());
    }
    let text = text.trim_end_matches('\n');
    if text.trim().is_empty() || text.chars().count() > select::MOST * 4 {
        return Err("There is nothing to write".into());
    }
    let lines = account.takes_lines(t.app.as_deref());
    let written = if lines { text.to_string() } else { commonty_voice::typing::on_one_line(text) };
    back(there, &t)?;
    if !there.selected().is_ok_and(|s| same(&s, &t.text)) {
        return Err("Other words are selected there now, so nothing was replaced".into());
    }
    let done = there.put(&written);
    // typed in part: it is not known what stands there
    let kept = done.is_ok().then(|| written.clone());
    let _ = sitting.memory(|l: &mut Live| if let Some(n) = l.taken.as_mut().filter(|n| n.id == id) { n.written = kept });
    done?;
    let (lines, stays) = (lines || !text.contains('\n'), stays(there, &t.text));
    Ok(json!({ "stays": stays, "told": if stays { Some(STAYS) } else { (!lines).then_some(ONE_LINE) } }))
}

/// Whether the old words may go there again: the rule the answer was written by. On one line they would not be the old words
fn undoable(account: &Account, t: &Taken) -> Result<(), String> {
    if t.text.contains(['\n', '\r']) && !account.takes_lines(t.app.as_deref()) { Err(NO_LINES.into()) } else { Ok(()) }
}

/// Brings the old words back, if what was written still stands right before the cursor
pub(crate) fn write_back(sitting: &Sitting, there: &mut dyn There, account: &Account, id: u64) -> Result<Value, String> {
    let t = this(sitting, id)?;
    if select::allowed(account, t.app.as_deref()) == May::No {
        return Err("Dictation is off in that app".into());
    }
    let written = t.written.clone().ok_or("Nothing was replaced")?;
    undoable(account, &t)?;
    back(there, &t)?;
    there.select_back(written.chars().count()).map_err(|e| match e {
        TypeError::Refused(why) => why,
        TypeError::Unsuitable => "The words could not be selected there".into(),
    })?;
    // the app says what is selected a moment later
    let until = Instant::now() + SHOWS;
    while !there.selected().is_ok_and(|s| same(&s, &written)) {
        if Instant::now() > until {
            there.let_go();
            return Err("The text was changed since, so it stays".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    there.put(&t.text)?;
    let _ = sitting.memory(|l: &mut Live| if let Some(n) = l.taken.as_mut().filter(|n| n.id == id) { n.written = None });
    Ok(json!({}))
}

#[cfg(all(test, unix))]
#[path = "command_tests.rs"]
mod tests;
