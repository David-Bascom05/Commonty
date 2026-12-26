//! Transcripts beside recordings and subtitles for Movies (dictation.md,
//! Recordings in Files; Subtitles for Movies), as WebVTT.

/// Recognised speech, times in seconds from the start of the recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f32,
    pub end: f32,
    pub text: String,
    pub lang: Option<String>,
}

use crate::text::is_cjk;

fn stamp(t: f32) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn escape(s: &str) -> String {
    // a cue's text may not hold "-->" or markup; a line break ends a cue
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\r', '\n'], " ")
}

pub fn vtt(cues: &[Segment]) -> String {
    let mut out = String::from("WEBVTT\n");
    for c in cues {
        let text = escape(c.text.trim());
        if text.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{} --> {}\n{}\n", stamp(c.start), stamp(c.end.max(c.start)), text));
    }
    out
}

/// A subtitle cue's lines.
pub fn vtt_lines(cues: &[(f32, f32, Vec<String>)]) -> String {
    let mut out = String::from("WEBVTT\n");
    for (s, e, lines) in cues {
        let body: Vec<String> = lines.iter().map(|l| escape(l)).collect();
        out.push_str(&format!("\n{} --> {}\n{}\n", stamp(*s), stamp(*e), body.join("\n")));
    }
    out
}

/// The text of a WebVTT file, for search.
pub fn text_of(vtt: &str) -> String {
    let mut out = Vec::new();
    for line in vtt.lines() {
        let l = line.trim();
        if l.is_empty() || l == "WEBVTT" || l.starts_with("WEBVTT ") || l.contains("-->") || l.starts_with("NOTE") {
            continue;
        }
        let mut t = String::new();
        let mut in_tag = false;
        for c in l.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => t.push(c),
                _ => {}
            }
        }
        out.push(t.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
    }
    out.join(" ")
}

pub fn transcript_name(file: &str) -> String {
    format!("{file}.transcript.vtt")
}

pub fn is_transcript(file: &str) -> bool {
    file.ends_with(".transcript.vtt") || file.ends_with(".auto.vtt")
}

/// `film.mkv` with Mandarin heard -> `film.zh.auto.vtt`.
pub fn subtitle_name(video: &str, lang: &str) -> String {
    let stem = match video.rfind('.') {
        Some(i) if i > 0 && !video[i..].contains('/') => &video[..i],
        _ => video,
    };
    format!("{stem}.{lang}.auto.vtt")
}

/// Movies makes subtitles only for a video with none, unless asked anyway.
pub fn needs_subtitles(embedded_text_tracks: usize, sidecars: usize, asked_anyway: bool) -> bool {
    asked_anyway || (embedded_text_tracks == 0 && sidecars == 0)
}

/// Columns a line takes on screen: CJK characters count two.
pub fn width(s: &str) -> usize {
    s.chars().map(|c| if is_cjk(c) { 2 } else { 1 }).sum()
}

pub const LINE: usize = 42;

/// Cuts recognised segments into subtitle cues of at most two lines of
/// `LINE` columns, breaking at sentence ends first, then at spaces or
/// between CJK characters; each cue's time is its share of the segment.
pub fn cues(segments: &[Segment]) -> Vec<(f32, f32, Vec<String>)> {
    let mut out = Vec::new();
    for seg in segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        let pieces = split_cues(text);
        let total: usize = pieces.iter().map(|p| width(&p.join(" "))).sum::<usize>().max(1);
        let span = (seg.end - seg.start).max(0.0);
        let mut t = seg.start;
        for p in pieces {
            let share = width(&p.join(" ")) as f32 / total as f32 * span;
            out.push((t, t + share, p));
            t += share;
        }
    }
    out
}

fn units(text: &str) -> Vec<String> {
    // words, with each CJK character its own unit, punctuation attached
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let mut cur = String::new();
        for c in word.chars() {
            if is_cjk(c) {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            } else if !c.is_alphanumeric() && cur.is_empty() && !out.is_empty() && c != '"' && c != '\'' {
                // punctuation after a CJK character stays with it
                out.last_mut().unwrap().push(c);
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        if let Some(l) = out.last_mut() {
            l.push(' ');
        }
    }
    out
}

fn join_units(us: &[String]) -> String {
    let mut s = String::new();
    for u in us {
        s.push_str(u);
    }
    s.trim().to_string()
}

fn split_lines(us: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    for u in us {
        let candidate = join_units(&[cur.clone(), vec![u.clone()]].concat());
        if !cur.is_empty() && width(&candidate) > LINE {
            lines.push(join_units(&cur));
            cur.clear();
        }
        cur.push(u.clone());
    }
    if !cur.is_empty() {
        lines.push(join_units(&cur));
    }
    lines
}

fn ends_sentence(u: &str) -> bool {
    u.trim_end().ends_with(['.', '?', '!', '。', '？', '！'])
}

fn split_cues(text: &str) -> Vec<Vec<String>> {
    let us = units(text);
    // sentences first
    let mut sentences: Vec<Vec<String>> = vec![Vec::new()];
    for u in us {
        let end = ends_sentence(&u);
        sentences.last_mut().unwrap().push(u);
        if end {
            sentences.push(Vec::new());
        }
    }
    let mut cues = Vec::new();
    for s in sentences.into_iter().filter(|s| !s.is_empty()) {
        let lines = split_lines(&s);
        for pair in lines.chunks(2) {
            cues.push(pair.to_vec());
        }
    }
    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(s: f32, e: f32, t: &str) -> Segment {
        Segment { start: s, end: e, text: t.into(), lang: None }
    }

    #[test]
    fn writes_and_reads_vtt() {
        let v = vtt(&[seg(0.0, 2.5, "Hello <b>world</b> & co --> now"), seg(3661.25, 3662.0, "Later\nline")]);
        assert!(v.starts_with("WEBVTT\n"));
        assert!(v.contains("00:00:00.000 --> 00:00:02.500\nHello &lt;b&gt;world&lt;/b&gt; &amp; co --&gt; now\n"));
        assert!(v.contains("01:01:01.250 --> 01:01:02.000\nLater line\n"));
        assert_eq!(text_of(&v), "Hello <b>world</b> & co --> now Later line");
    }

    #[test]
    fn names() {
        assert_eq!(transcript_name("Calls/meeting.m4a"), "Calls/meeting.m4a.transcript.vtt");
        assert_eq!(subtitle_name("Films/The Film.mkv", "zh"), "Films/The Film.zh.auto.vtt");
        assert!(is_transcript("a.m4a.transcript.vtt"));
        assert!(!needs_subtitles(1, 0, false));
        assert!(!needs_subtitles(0, 1, false));
        assert!(needs_subtitles(0, 0, false));
        assert!(needs_subtitles(2, 0, true));
    }

    #[test]
    fn cues_fit_two_lines() {
        let long = "This is a fairly long sentence that will certainly not fit on one subtitle line at all. Short one. And here is another sentence that goes on and on and on for quite a while longer than two lines would ever allow on a screen.";
        let cs = cues(&[seg(10.0, 30.0, long)]);
        assert!(cs.len() >= 4);
        for (s, e, lines) in &cs {
            assert!(lines.len() <= 2 && !lines.is_empty());
            assert!(lines.iter().all(|l| width(l) <= LINE), "{lines:?}");
            assert!(e >= s);
        }
        assert!((cs.first().unwrap().0 - 10.0).abs() < 1e-3);
        assert!((cs.last().unwrap().1 - 30.0).abs() < 1e-2);
        assert!(cs.iter().any(|c| c.2 == vec!["Short one.".to_string()]), "a sentence end starts a cue");
    }

    #[test]
    fn chinese_lines_count_double_width() {
        let zh = "西班牙人开始了长达三个世纪的殖民时期，这段历史对拉丁美洲的语言和文化产生了深远的影响。";
        let cs = cues(&[seg(0.0, 8.0, zh)]);
        for (_, _, lines) in &cs {
            assert!(lines.iter().all(|l| width(l) <= LINE && !l.contains(' ')), "{lines:?}");
        }
        let joined: String = cs.iter().flat_map(|c| c.2.clone()).collect();
        assert_eq!(joined, zh);
    }
}
