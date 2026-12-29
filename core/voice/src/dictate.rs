//! Running Dictation (docs/design/dictation.md, How it fits together): audio
//! to recognised text to the text that is typed, and a recorded meeting to
//! its transcript and notes. Everything goes through the runtime's `Backend`,
//! so it runs the same on this device's engine, a helper's, or a script in
//! the tests. Audio is only read here; the caller zeroes it.
use commonty_ai_runtime::backend::{Backend, Event, Flow, Job, Limits, Message};

use crate::cleanup;
use crate::history::{self, Record};
use crate::meeting::{self, Meeting, Speech};
use crate::pipeline::{self, Mode, Outcome};
use crate::settings::{Account, Device};
use crate::tone::{self, Tone};
use crate::transcript::Segment;
use crate::vocab::Vocabulary;

/// The sample rate of everything handed in.
pub const RATE: usize = crate::audio::RATE as usize;

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// the app is one never dictated into (a password manager)
    NeverHere,
    /// no speech was recognised
    NothingHeard,
    Engine(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NeverHere => write!(f, "Dictation is off in this app"),
            Refused::NothingHeard => write!(f, "Nothing was heard"),
            Refused::Engine(e) => write!(f, "{e}"),
        }
    }
}

/// Recognises samples: the segments with their times, in seconds from the start.
pub fn recognise(ears: &dyn Backend, pcm: &[f32], device: &Device, vocab: &Vocabulary) -> Result<Vec<Segment>, Refused> {
    if pcm.is_empty() {
        return Ok(Vec::new());
    }
    let job = Job::Transcribe { pcm: pcm.to_vec(), languages: device.languages.clone(), context: vocab.context(400) };
    let mut out = Vec::new();
    let ran = ears.run(&job, &mut |e| {
        if let Event::Segment { start, end, text, lang } = e {
            out.push(Segment { start, end, text, lang });
        }
        Flow::Go
    });
    if let Job::Transcribe { mut pcm, .. } = job {
        pcm.iter_mut().for_each(|s| *s = 0.0);
    }
    ran.map_err(|e| Refused::Engine(e.to_string()))?;
    Ok(out)
}

pub struct Dictated {
    pub outcome: Outcome,
    /// what history keeps, if it keeps anything
    pub record: Option<Record>,
    pub lang: Option<String>,
    /// the tone left out the full stop at the text's end
    pub stop_left_out: bool,
    /// Clean-up still to do, behind the text that is typed now (`dictate_now`): what the model would make of it.
    pub tidy: Option<Tidy>,
}

/// What the clean-up model is given after the text has been typed: the words as heard, the vocabulary, the room its answer may take.
#[derive(Clone)]
pub struct Tidy {
    pub raw: String,
    pub vocab: Vocabulary,
    pub room: u32,
    pub tone: Tone,
    pub lang: Option<String>,
}

impl Tidy {
    /// Runs the model. The cleaned text, if it passed the guard and says something other than the raw text; otherwise None.
    pub fn run(&self, brain: &dyn Backend) -> Option<String> {
        let room = self.room;
        let mut cleaner = |messages: &[Message]| -> Option<String> {
            let job = Job::Generate { messages: messages.to_vec(), tools: vec![], limits: Limits { max_output: room, ..Limits::default() }, slot: None, shape: None, start: false };
            let mut answer = String::new();
            brain
                .run(&job, &mut |e| {
                    if let Event::Text { text } = e {
                        answer.push_str(&text);
                    }
                    Flow::Go
                })
                .ok()?;
            Some(answer)
        };
        let out = pipeline::process(&self.raw, Mode::Clean, &self.vocab, Some(&mut cleaner));
        let plain = pipeline::process(&self.raw, Mode::Clean, &self.vocab, None).text;
        let toned = |text: &str| tone::apply(text, self.tone, self.lang.as_deref(), &self.vocab);
        let (text, plain) = (toned(&out.text), toned(&plain));
        (out.note.is_none() && text != plain).then_some(text)
    }
}

/// One dictation, from the samples to the text to type. `brain` is the
/// clean-up model, when there is one; its answer passes the guard or is not
/// used. The text a model wrote never goes where `account` says not to.
#[allow(clippy::too_many_arguments)]
pub fn dictate(
    ears: &dyn Backend,
    brain: Option<&dyn Backend>,
    pcm: &[f32],
    app: Option<&str>,
    account: &Account,
    device: &Device,
    vocab: &Vocabulary,
    device_name: &str,
    id: &str,
    now: u64,
) -> Result<Dictated, Refused> {
    dictation(ears, brain, false, pcm, app, account, device, vocab, device_name, id, now)
}

/// As `dictate`, but the clean-up model is not waited for: the text comes at once, as the recogniser wrote it with the spoken
/// punctuation and the vocabulary applied, and what the model would make of it is left in `tidy` to run behind it.
#[allow(clippy::too_many_arguments)]
pub fn dictate_now(
    ears: &dyn Backend,
    brain: Option<&dyn Backend>,
    pcm: &[f32],
    app: Option<&str>,
    account: &Account,
    device: &Device,
    vocab: &Vocabulary,
    device_name: &str,
    id: &str,
    now: u64,
) -> Result<Dictated, Refused> {
    dictation(ears, brain, true, pcm, app, account, device, vocab, device_name, id, now)
}

#[allow(clippy::too_many_arguments)]
fn dictation(
    ears: &dyn Backend,
    brain: Option<&dyn Backend>,
    later: bool,
    pcm: &[f32],
    app: Option<&str>,
    account: &Account,
    device: &Device,
    vocab: &Vocabulary,
    device_name: &str,
    id: &str,
    now: u64,
) -> Result<Dictated, Refused> {
    let mode = account.mode_for(app).ok_or(Refused::NeverHere)?;
    let tone = account.tone_for(app);
    let mut segments = recognise(ears, pcm, device, vocab)?;
    // a sound that is no speech is not typed
    segments.iter_mut().for_each(|s| s.text = crate::marks::without(&s.text));
    segments.retain(|s| !s.text.trim().is_empty());
    let raw = segments.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    if raw.is_empty() {
        return Err(Refused::NothingHeard);
    }
    let lang = segments.iter().find_map(|s| s.lang.clone());
    // a cleaned sentence is about as long as the dictated one (the guard refuses twice as long): room for
    // that and a little more, never a thousand tokens of a model that wanders
    let room = ((raw.chars().count() / 2) as u32 + 48).min(1024);
    let mut cleaner = |messages: &[Message]| -> Option<String> {
        let brain = brain?;
        let job = Job::Generate { messages: messages.to_vec(), tools: vec![], limits: Limits { max_output: room, ..Limits::default() }, slot: None, shape: None, start: false };
        let mut answer = String::new();
        brain
            .run(&job, &mut |e| {
                if let Event::Text { text } = e {
                    answer.push_str(&text);
                }
                Flow::Go
            })
            .ok()?;
        Some(answer)
    };
    // Chinese is typed as heard unless the account asked for it cleaned: no wait, and nothing for the model to translate
    let skip = !account.clean_up_chinese && crate::text::is_chinese(lang.as_deref(), &raw);
    let cleaning = mode == Mode::Clean && brain.is_some() && !skip;
    // what the person took back is not typed; history has it, as it was heard. Never in a terminal, nor where the app may be one
    // (Wayland names none: clean-up is off there)
    let said = if mode == Mode::Clean { crate::amend::amend(&raw) } else { raw.clone() };
    let mut outcome = pipeline::process(&said, mode, vocab, if cleaning && !later { Some(&mut cleaner) } else { None });
    outcome.raw = raw;
    // what is left for the model to do once the text has gone out
    let tidy = (cleaning && later && cleanup::worth_cleaning(&outcome.text) && outcome.command.is_none()).then(|| Tidy { raw: said, vocab: vocab.clone(), room, tone, lang: lang.clone() });
    // (after the model's need was judged: a stop left out is none that is missing.) What a command made is not touched
    let mut stop_left_out = false;
    if outcome.command.is_none() || outcome.note.is_some() {
        let ended = outcome.text.ends_with(['.', '。']);
        outcome.text = tone::apply(&outcome.text, tone, lang.as_deref(), vocab);
        stop_left_out = ended && !outcome.text.ends_with(['.', '。']);
    }
    // ("scratch that" alone is said to Dictation: no text)
    let record = (history::keep(account.history, false) && !(outcome.text.is_empty() && crate::spoken::only_scratches(&outcome.raw))).then(|| Record {
        id: id.to_string(),
        text: outcome.text.clone(),
        raw: outcome.raw.clone(),
        lang: lang.clone(),
        mode,
        app: app.map(String::from),
        device: device_name.to_string(),
        at: now,
    });
    Ok(Dictated { outcome, record, lang, stop_left_out, tidy })
}

/// A recorded meeting: each window of speech is recognised and its lines
/// placed by time in the whole recording. `speech` is what the VAD found;
/// `notes` are the person's own, with their times.
#[allow(clippy::too_many_arguments)]
pub fn meeting(ears: &dyn Backend, pcm: &[f32], speech: &[Speech], notes: &[(f32, String)], title: &str, id: &str, now: u64, device: &Device, vocab: &Vocabulary) -> Result<Meeting, Refused> {
    let mut m = Meeting { id: id.to_string(), title: title.to_string(), started: now, lines: Vec::new(), notes: Vec::new(), summary: None };
    for w in meeting::windows(speech) {
        let from = ((w.start.max(0.0) * RATE as f32) as usize).min(pcm.len());
        let to = ((w.end.max(0.0) * RATE as f32) as usize).min(pcm.len());
        for mut s in recognise(ears, &pcm[from..to], device, vocab)? {
            s.start += w.start;
            s.end += w.start;
            m.heard(s);
        }
    }
    for (at, text) in notes {
        m.note(*at, text);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai_runtime::backend::Scripted;

    fn heard(texts: &[(f32, f32, &str)]) -> Vec<Event> {
        texts.iter().map(|(a, b, t)| Event::Segment { start: *a, end: *b, text: t.to_string(), lang: Some("en".into()) }).collect()
    }

    fn run(ears: &Scripted, brain: Option<&Scripted>, app: Option<&str>, account: &Account) -> Result<Dictated, Refused> {
        dictate(ears, brain.map(|b| b as &dyn Backend), &[0.1; 1600], app, account, &Device::default(), &Vocabulary::default(), "laptop", "d1", 1000)
    }

    #[test]
    fn each_app_gets_its_tone_and_a_terminal_none() {
        let mut account = Account { tone: Tone::Relaxed, ..Account::default() };
        account.tones.insert("slack".into(), Tone::Small);
        account.tones.insert("thunderbird".into(), Tone::Full);
        account.tones.insert("konsole".into(), Tone::Small);
        let said = "Are you there? See you at five.";
        for (app, written) in [
            (Some("Slack.exe"), "are you there? see you at five"),
            (Some("Thunderbird"), said),
            (Some("Firefox"), "Are you there? See you at five"),
            (None, "Are you there? See you at five"),
            (Some("konsole"), said),
        ] {
            // no model on the device: the same; and with one it is not asked for a stop that the tone left out
            for brain in [None, Some(&Scripted::text(&[]))] {
                let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, said)])]);
                let d = dictate_now(&ears, brain.map(|b| b as &dyn Backend), &[0.1; 1600], app, &account, &Device::default(), &Vocabulary::default(), "laptop", "d1", 1).unwrap();
                assert_eq!((d.outcome.text.as_str(), d.outcome.raw.as_str(), d.tidy.is_some()), (written, said, false), "{app:?}");
                assert_eq!(d.stop_left_out, written != said);
                assert_eq!(d.record.unwrap().text, written, "the history has what was typed");
            }
        }
        // what the model makes of it afterwards, for the history, is in the same tone
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, "So um we should ship it on Monday.")])]);
        let brain = Scripted::text(&["So we should ship it on Monday."]);
        let d = dictate_now(&ears, Some(&brain), &[0.1; 1600], Some("Slack"), &account, &Device::default(), &Vocabulary::default(), "laptop", "d1", 1).unwrap();
        assert_eq!(d.outcome.text, "so um we should ship it on Monday");
        assert_eq!(d.tidy.unwrap().run(&brain).as_deref(), Some("so we should ship it on Monday"));
    }

    #[test]
    fn a_dictation_is_cleaned_kept_and_typed() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, "so um hello"), (1.0, 2.0, "world")])]);
        let brain = Scripted::text(&["so hello world"]);
        let r = run(&ears, Some(&brain), Some("Firefox"), &Account::default());
        // the guard may refuse a model that dropped words; either way the words come out
        let d = r.unwrap();
        assert!(d.outcome.text.to_lowercase().contains("hello"));
        assert_eq!(d.outcome.raw, "so um hello world");
        let rec = d.record.unwrap();
        assert_eq!((rec.id.as_str(), rec.at, rec.app.as_deref(), rec.device.as_str()), ("d1", 1000, Some("Firefox"), "laptop"));
        assert_eq!(d.lang.as_deref(), Some("en"));
    }

    #[test]
    fn the_text_comes_at_once_and_the_clean_up_is_left_to_run_behind_it() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 2.0, "so um i think we should ship it on friday no wait monday")])]);
        let brain = Scripted::text(&["So I think we should ship it on Monday."]);
        let d = dictate_now(&ears, Some(&brain), &[0.1; 1600], Some("Firefox"), &Account::default(), &Device::default(), &Vocabulary::default(), "laptop", "d1", 1000).unwrap();
        assert!(brain.asked.lock().unwrap().is_empty(), "the model was not waited for");
        assert!(d.outcome.text.contains("um i think"), "what was said is what comes out now: {:?}", d.outcome.text);
        let tidy = d.tidy.expect("something for the model to do");
        // behind it: the model's answer, which passed the guard, is what replaces it in history
        assert_eq!(tidy.run(&brain).as_deref(), Some("So I think we should ship it on Monday."));
        // a model that says something wrong gives nothing
        let wrong = Scripted::text(&["Buy milk and eggs from the shop on the corner."]);
        assert_eq!(tidy.run(&wrong), None);
        // a sentence that needs nothing has nothing left to do
        let ears2 = Scripted::answering(vec![heard(&[(0.0, 2.0, "Please remember to buy milk.")])]);
        let d2 = dictate_now(&ears2, Some(&brain), &[0.1; 1600], Some("Firefox"), &Account::default(), &Device::default(), &Vocabulary::default(), "laptop", "d2", 1000).unwrap();
        assert!(d2.tidy.is_none());
    }

    #[test]
    fn a_sentence_the_recogniser_wrote_cleanly_is_typed_without_waiting_for_the_model() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 2.0, "Please remember to buy milk, eggs, and bread.")])]);
        let brain = Scripted::text(&["never asked"]);
        let d = run(&ears, Some(&brain), Some("Firefox"), &Account::default()).unwrap();
        assert_eq!(d.outcome.text, "Please remember to buy milk, eggs, and bread.");
        assert!(brain.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn what_is_taken_back_is_not_typed_and_history_has_it_as_it_was_heard() {
        let said = "Let's meet on Wednesday, no wait, Thursday.";
        let now = |app: Option<&str>, account: &Account| {
            let ears = Scripted::answering(vec![heard(&[(0.0, 2.0, said)])]);
            dictate_now(&ears, Some(&Scripted::text(&["x"])), &[0.1; 1600], app, account, &Device::default(), &Vocabulary::default(), "laptop", "d1", 1000).unwrap()
        };
        let d = now(Some("Firefox"), &Account::default());
        assert_eq!((d.outcome.text.as_str(), d.outcome.raw.as_str()), ("Let's meet on Thursday.", said));
        let kept = d.record.unwrap();
        assert_eq!((kept.text.as_str(), kept.raw.as_str()), ("Let's meet on Thursday.", said));
        assert!(d.tidy.is_none(), "nothing is left for the model");
        // a terminal, a person who wants it as heard, and Wayland, which does not say which app it is
        let off = Account { clean_up: false, ..Account::default() };
        for (app, account) in [(Some("kitty"), &Account::default()), (Some("Firefox"), &off), (None, &off)] {
            assert_eq!(now(app, account).outcome.text, said, "{app:?}");
        }
    }

    #[test]
    fn chinese_is_typed_as_heard_without_asking_the_model_unless_the_account_says_so() {
        let said = |lang: &str| vec![Event::Segment { start: 0.0, end: 2.0, text: "我们明天开会 嗯 下午四点".into(), lang: Some(lang.into()) }];
        let ears = Scripted::answering(vec![said("zh"), said("zh"), said("zh")]);
        let brain = Scripted::text(&["我们明天开会，下午四点。"]);
        let d = run(&ears, Some(&brain), Some("Firefox"), &Account::default()).unwrap();
        assert_eq!(d.outcome.text, "我们明天开会嗯下午四点", "as heard: the filler stays, only the spaces between Chinese characters go");
        assert!(brain.asked.lock().unwrap().is_empty(), "the model was not asked, so nothing was waited for");
        // the person asked for it: now it is asked
        let on = Account { clean_up_chinese: true, ..Account::default() };
        run(&ears, Some(&brain), Some("Firefox"), &on).unwrap();
        assert_eq!(brain.asked.lock().unwrap().len(), 1);
        // and English is cleaned as ever
        let english = Scripted::answering(vec![heard(&[(0.0, 1.0, "hello there")])]);
        let brain2 = Scripted::text(&["Hello there."]);
        run(&english, Some(&brain2), Some("Firefox"), &Account::default()).unwrap();
        assert_eq!(brain2.asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_password_manager_is_refused_before_anything_is_recognised() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, "secret")])]);
        assert_eq!(run(&ears, None, Some("KeePassXC"), &Account::default()).err(), Some(Refused::NeverHere));
        assert!(ears.asked.lock().unwrap().is_empty(), "the audio was never given to a model");
    }

    #[test]
    fn terminals_and_raw_never_reach_the_clean_up_model() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, "ls dash l")]), heard(&[(0.0, 1.0, "hello")])]);
        let brain = Scripted::text(&["rm -rf /"]);
        let d = run(&ears, Some(&brain), Some("Konsole"), &Account::default()).unwrap();
        assert_eq!(d.outcome.text, "ls dash l");
        let off = Account { clean_up: false, ..Account::default() };
        let d = run(&ears, Some(&brain), Some("Firefox"), &off).unwrap();
        assert_eq!(d.outcome.text, "hello");
        assert!(brain.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn history_off_keeps_nothing_and_silence_is_refused() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, "hello")]), heard(&[]), heard(&[(0.0, 1.0, "   ")])]);
        let off = Account { history: crate::history::Retention::Off, ..Account::default() };
        assert!(run(&ears, None, None, &off).unwrap().record.is_none());
        assert_eq!(run(&ears, None, None, &Account::default()).err(), Some(Refused::NothingHeard));
        assert_eq!(run(&ears, None, None, &Account::default()).err(), Some(Refused::NothingHeard));
    }

    #[test]
    fn what_whisper_writes_for_a_sound_is_not_typed() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 1.0, " [BLANK_AUDIO]")]), heard(&[(0.0, 1.0, "Bring the book."), (1.0, 2.0, "[BLANK_AUDIO]")])]);
        assert_eq!(run(&ears, None, None, &Account::default()).err(), Some(Refused::NothingHeard));
        let d = run(&ears, None, None, &Account::default()).unwrap();
        assert_eq!((d.outcome.text.as_str(), d.outcome.raw.as_str()), ("Bring the book.", "Bring the book."));
    }

    #[test]
    fn a_meeting_places_each_window_in_the_whole_recording() {
        let ears = Scripted::answering(vec![heard(&[(0.0, 2.0, "first topic")]), heard(&[(0.5, 3.0, "second topic")])]);
        let pcm = vec![0.2f32; RATE * 60];
        let speech = [Speech { start: 1.0, end: 5.0 }, Speech { start: 20.0, end: 25.0 }];
        let notes = [(21.0, "follow up with Sam".to_string())];
        let m = meeting(&ears, &pcm, &speech, &notes, "Standup", "m1", 5, &Device::default(), &Vocabulary::default()).unwrap();
        assert_eq!(m.lines.len(), 2);
        assert_eq!((m.lines[0].start, m.lines[0].text.as_str()), (1.0, "first topic"));
        assert_eq!((m.lines[1].start, m.lines[1].end), (20.5, 23.0));
        assert!(m.document().contains("follow up with Sam"));
        // each job was handed only its own window
        let asked = ears.asked.lock().unwrap();
        let lens: Vec<usize> = asked.iter().map(|j| if let Job::Transcribe { pcm, .. } = j { pcm.len() } else { 0 }).collect();
        assert_eq!(lens, vec![RATE * 4, RATE * 5]);
    }
}
