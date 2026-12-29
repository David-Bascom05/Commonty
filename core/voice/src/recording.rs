//! Recordings and subtitles (docs/design/dictation.md, Recordings in Files
//! and Subtitles for Movies): which media files a device transcribes now,
//! and a decoded file turned into its transcript or subtitle file. Decoding
//! is not here (ffmpeg in Movies' sandbox hands over 16 kHz mono samples);
//! nothing is written here either: the caller stores the files returned.
use std::collections::HashSet;

use commonty_ai_runtime::backend::Backend;

use crate::claims::{self, Auto, Claim, Decision};
use crate::dictate::{self, Refused};
use crate::library::{Entry, Kind};
use crate::meeting::{self, Speech};
use crate::settings::Device;
use crate::transcript::{self, Segment};
use crate::vocab::Vocabulary;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    /// the file's path in the member's space ("Calls/a.m4a")
    pub path: String,
    pub id: String,
    /// when it was added, seconds since the epoch
    pub added: u64,
}

/// The files of a listing (path, time added) as media to consider, and every path
/// there is, so a transcript already beside a recording is found. Transcripts and
/// subtitle files are never media to transcribe.
pub fn from_listing(listing: &[(String, u64)]) -> (Vec<Media>, HashSet<String>) {
    let all: HashSet<String> = listing.iter().map(|(p, _)| p.clone()).collect();
    let media = listing
        .iter()
        .filter(|(p, _)| path_ok(p) && !transcript::is_transcript(p))
        .map(|(p, t)| Media { path: p.clone(), id: id_of(p), added: *t })
        .collect();
    (media, all)
}

/// A file's claim id: a hash of its path, so no name is written into a claim.
pub fn id_of(path: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(path.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The files this device should transcribe now, oldest added first: wanted
/// by the account's rule, with no transcript yet, and not claimed by a
/// device that is still at it. `claim_of` reads a file's claim record.
/// `phone` devices only ever do what they are asked to (Auto does not apply).
pub fn plan<'a>(auto: &Auto, files: &'a [Media], existing: &HashSet<String>, claim_of: &dyn Fn(&str) -> Option<Claim>, me: &str, now: u64, phone: bool) -> Vec<&'a Media> {
    if phone {
        return Vec::new();
    }
    let mut todo: Vec<&Media> = files
        .iter()
        .filter(|f| auto.wants(&f.path) && !transcript::is_transcript(&f.path))
        .filter(|f| !existing.contains(&transcript::transcript_name(&f.path)))
        .filter(|f| claims::decide(claim_of(&f.id).as_ref(), me, now) != Decision::Leave)
        .collect();
    todo.sort_by(|a, b| a.added.cmp(&b.added).then_with(|| a.path.cmp(&b.path)));
    todo
}

/// A file path the window may ask to transcribe: relative to the member's
/// space, plain parts only, a recording, and never the app's own folders.
pub fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() < 1024
        && !path.chars().any(char::is_control)
        && !path.contains('\\')
        && !path.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        && !path.starts_with(".commonty/")
        && claims::is_media(path)
}

pub struct Transcribed {
    /// the WebVTT file's text
    pub vtt: String,
    /// the language heard most
    pub language: Option<String>,
    /// the whole text, for the library and for search
    pub text: String,
    pub segments: Vec<Segment>,
}

/// A decoded recording, recognised window by window (the VAD's speech, cut
/// at pauses and at 30 s) and written as WebVTT.
/// `still` is asked before each window: false (the lock came) ends the work there.
pub fn transcribe(ears: &dyn Backend, pcm: &[f32], speech: &[Speech], device: &Device, vocab: &Vocabulary, still: &dyn Fn() -> bool) -> Result<Transcribed, Refused> {
    let mut segments: Vec<Segment> = Vec::new();
    for w in meeting::windows(speech) {
        if !still() {
            return Err(Refused::Engine("stopped".into()));
        }
        let from = ((w.start.max(0.0) * dictate::RATE as f32) as usize).min(pcm.len());
        let to = ((w.end.max(0.0) * dictate::RATE as f32) as usize).min(pcm.len());
        for mut s in dictate::recognise(ears, &pcm[from..to], device, vocab)? {
            if s.text.trim().is_empty() {
                continue;
            }
            // a window has no timestamps of its own beyond its segments
            s.start += w.start;
            s.end += w.start;
            segments.push(s);
        }
    }
    if segments.is_empty() {
        return Err(Refused::NothingHeard);
    }
    segments.sort_by(|a, b| a.start.total_cmp(&b.start));
    let language = main_language(&segments);
    let text = segments.iter().map(|s| s.text.trim()).collect::<Vec<_>>().join(" ");
    Ok(Transcribed { vtt: transcript::vtt(&segments), language, text, segments })
}

fn main_language(segments: &[Segment]) -> Option<String> {
    let mut count: Vec<(String, f32)> = Vec::new();
    for s in segments {
        if let Some(l) = &s.lang {
            match count.iter_mut().find(|(k, _)| k == l) {
                Some(c) => c.1 += s.end - s.start,
                None => count.push((l.clone(), s.end - s.start)),
            }
        }
    }
    count.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(l, _)| l)
}

/// The transcript as the library keeps it (found by search with the rest).
pub fn entry(path: &str, id: &str, t: &Transcribed, now: u64) -> Entry {
    let name = path.rsplit('/').next().unwrap_or(path);
    Entry { id: id.to_string(), kind: Kind::Transcript, folder: "Recordings".into(), title: name.to_string(), text: t.text.clone(), created: now, edited: now }
}

pub struct Subtitles {
    /// the sidecar's name beside the video (`film.en.auto.vtt`)
    pub name: String,
    pub vtt: String,
}

/// The language heard as a file-name part: a plain code, else `und`.
pub fn language_code(t: &Transcribed) -> String {
    t.language.as_deref().filter(|l| l.len() <= 8 && l.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')).unwrap_or("und").to_string()
}

/// Subtitles for a video: made only when it has none (or the member asked
/// anyway), as `<name>.<lang>.auto.vtt` in the language heard.
pub fn subtitles(video: &str, embedded_text_tracks: usize, sidecars: usize, asked_anyway: bool, t: &Transcribed) -> Option<Subtitles> {
    if !transcript::needs_subtitles(embedded_text_tracks, sidecars, asked_anyway) {
        return None;
    }
    let lang = language_code(t);
    Some(Subtitles { name: transcript::subtitle_name(video, &lang), vtt: t.vtt.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai_runtime::backend::{Event, Scripted};

    fn media(path: &str, id: &str, added: u64) -> Media {
        Media { path: path.into(), id: id.into(), added }
    }

    fn seg(a: f32, b: f32, t: &str, l: &str) -> Event {
        Event::Segment { start: a, end: b, text: t.into(), lang: Some(l.into()) }
    }

    #[test]
    fn the_plan_follows_the_rule_the_claims_and_what_exists() {
        let files = vec![
            media("Calls/b.m4a", "2", 20),
            media("Calls/a.m4a", "1", 10),
            media("Calls/c.m4a", "3", 30),
            media("Calls/d.m4a", "4", 40),
            media("Photos/x.jpg", "5", 5),
            media("Other/e.m4a", "6", 1),
            media("Calls/a.m4a.transcript.vtt", "7", 11),
        ];
        let existing: HashSet<String> = ["Calls/d.m4a.transcript.vtt".to_string()].into();
        let now = 10_000;
        let fresh = Claim { file: "3".into(), device: "other".into(), at: now - 60 };
        let stale = Claim { file: "2".into(), device: "other".into(), at: now - 7200 };
        let claim_of = |id: &str| match id {
            "3" => Some(fresh.clone()),
            "2" => Some(stale.clone()),
            _ => None,
        };
        let auto = Auto::Folders(vec!["Calls".into()]);
        let p = plan(&auto, &files, &existing, &claim_of, "me", now, false);
        // c is claimed by a device still at it, d has its transcript, e is outside the folder
        assert_eq!(p.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["Calls/a.m4a", "Calls/b.m4a"]);
        assert!(plan(&Auto::Off, &files, &existing, &claim_of, "me", now, false).is_empty());
        assert!(plan(&Auto::Everything, &files, &existing, &claim_of, "me", now, true).is_empty(), "a phone only does what it is asked");
        assert_eq!(plan(&Auto::Everything, &files, &existing, &claim_of, "me", now, false).len(), 3);
    }

    #[test]
    fn a_listing_gives_the_media_to_consider_and_what_exists() {
        let listing = vec![("Calls/a.m4a".to_string(), 5), ("Calls/a.m4a.transcript.vtt".to_string(), 6), ("notes.txt".to_string(), 1), ("Films/f.mkv".to_string(), 2), (".commonty/x.mp3".to_string(), 3)];
        let (media, all) = from_listing(&listing);
        assert_eq!(media.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["Calls/a.m4a", "Films/f.mkv"]);
        assert!(all.contains("Calls/a.m4a.transcript.vtt"));
        assert_eq!(media[0].id.len(), 32);
        assert_ne!(media[0].id, media[1].id);
        let todo = plan(&Auto::Everything, &media, &all, &|_| None, "me", 100, false);
        assert_eq!(todo.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["Films/f.mkv"], "a.m4a has its transcript");
    }

    #[test]
    fn a_recording_becomes_a_transcript_with_times_and_a_language() {
        let ears = Scripted::answering(vec![vec![seg(0.0, 3.0, "hello there", "en")], vec![seg(0.0, 2.0, "second window", "en"), seg(2.0, 3.0, "  ", "en")]]);
        let pcm = vec![0.1f32; dictate::RATE * 60];
        let speech = [Speech { start: 2.0, end: 6.0 }, Speech { start: 30.0, end: 34.0 }];
        let t = transcribe(&ears, &pcm, &speech, &Device::default(), &Vocabulary::default(), &|| true).unwrap();
        assert_eq!(t.language.as_deref(), Some("en"));
        assert_eq!(t.segments.len(), 2);
        assert_eq!(t.segments[1].start, 30.0);
        assert!(t.vtt.starts_with("WEBVTT"));
        assert!(t.vtt.contains("00:00:30.000"));
        assert_eq!(transcript::text_of(&t.vtt).split_whitespace().count(), 4);
        let e = entry("Calls/a.m4a", "e1", &t, 99);
        assert_eq!((e.kind, e.title.as_str(), e.folder.as_str()), (Kind::Transcript, "a.m4a", "Recordings"));
        assert!(e.text.contains("second window"));
    }

    #[test]
    fn subtitles_keep_the_sounds_that_are_no_speech() {
        let ears = Scripted::answering(vec![vec![seg(0.0, 3.0, "[Music]", "en")]]);
        let t = transcribe(&ears, &vec![0.1f32; dictate::RATE * 4], &[Speech { start: 0.0, end: 3.0 }], &Device::default(), &Vocabulary::default(), &|| true).unwrap();
        assert!(t.vtt.contains("[Music]"));
    }

    #[test]
    fn only_plain_recordings_in_the_members_own_space_may_be_asked_for() {
        for ok in ["Calls/a.m4a", "x.wav", "a/b/c.MKV", "dictation/a letter.m4a"] {
            assert!(path_ok(ok), "{ok}");
        }
        for bad in ["", "/etc/x.mp3", "../x.mp3", "a/../x.mp3", "a//b.mp3", ".commonty/dictation/account.mp3", ".commonty/dictation/library/x.mp3", "a\\b.mp3", "notes.txt", "a/b.mp3\n", "./x.mp3"] {
            assert!(!path_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_lock_ends_the_work_before_the_next_window() {
        let ears = Scripted::answering(vec![vec![seg(0.0, 1.0, "one", "en")], vec![seg(0.0, 1.0, "two", "en")]]);
        let speech = [Speech { start: 0.0, end: 2.0 }, Speech { start: 10.0, end: 12.0 }];
        let asked = std::cell::Cell::new(0);
        let still = || { asked.set(asked.get() + 1); asked.get() < 2 };
        let r = transcribe(&ears, &[0.1; 16000 * 13], &speech, &Device::default(), &Vocabulary::default(), &still);
        assert!(matches!(r, Err(Refused::Engine(_))));
        assert_eq!(ears.asked.lock().unwrap().len(), 1, "only the first window was recognised");
    }

    #[test]
    fn nothing_said_is_not_a_transcript() {
        let ears = Scripted::answering(vec![vec![]]);
        let r = transcribe(&ears, &[0.0; 16000], &[Speech { start: 0.0, end: 1.0 }], &Device::default(), &Vocabulary::default(), &|| true);
        assert_eq!(r.err(), Some(Refused::NothingHeard));
    }

    #[test]
    fn subtitles_only_for_a_video_with_none_unless_asked() {
        let ears = Scripted::answering(vec![vec![seg(0.0, 2.0, "你好", "zh")]]);
        let t = transcribe(&ears, &[0.1; 32000], &[Speech { start: 0.0, end: 2.0 }], &Device::default(), &Vocabulary::default(), &|| true).unwrap();
        let s = subtitles("Films/film.mkv", 0, 0, false, &t).unwrap();
        assert_eq!(s.name, "Films/film.zh.auto.vtt");
        assert!(subtitles("Films/film.mkv", 1, 0, false, &t).is_none());
        assert!(subtitles("Films/film.mkv", 0, 1, false, &t).is_none());
        assert!(subtitles("Films/film.mkv", 1, 1, true, &t).is_some());
        // a language that is not a code never becomes part of a file name
        let mut odd = Transcribed { language: Some("../x".into()), ..t };
        assert_eq!(subtitles("a.mp4", 0, 0, false, &odd).unwrap().name, "a.und.auto.vtt");
        odd.language = None;
        assert_eq!(subtitles("a.mp4", 0, 0, false, &odd).unwrap().name, "a.und.auto.vtt");
    }
}
