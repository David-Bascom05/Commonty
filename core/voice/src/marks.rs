//! What Whisper writes where nobody speaks: `[BLANK_AUDIO]`, `(music)`, `*coughs*`. In subtitles these say something; in what a person
//! dictates they are words nobody said.

/// What stands in such a mark, in small letters, with spaces for `_`. Only these: brackets around anything else are the person's.
const SOUNDS: &[&str] = &[
    "blank audio", "no audio", "silence", "music", "music playing", "music plays", "soft music", "upbeat music", "applause", "laughter", "laughs", "laughing", "chuckles",
    "inaudible", "indistinct", "noise", "background noise", "beep", "beeping", "keyboard clicking", "cough", "coughs", "coughing", "sigh",
    "sighs", "sighing", "sniffs", "sniffling", "clears throat", "throat clearing", "breathing", "breathes deeply", "heavy breathing", "wind blowing", "door closes", "door opens",
    "footsteps", "speaking foreign language", "speaking in foreign language", "foreign language", "end of audio", "end playback",
];

/// The text without the marks, and without the space each leaves.
pub fn without(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['[', '(', '*', '\u{266a}', '\u{266b}']) {
        let open = rest[at..].chars().next().unwrap_or('[');
        let (before, from) = rest.split_at(at);
        let inner = &from[open.len_utf8()..];
        let close = match open {
            '[' => ']',
            '(' => ')',
            c => c,
        };
        let end = inner.find(close);
        let note = matches!(open, '\u{266a}' | '\u{266b}');
        let is = end.is_some_and(|e| {
            let said = inner[..e].replace('_', " ").trim().trim_end_matches('.').to_lowercase();
            SOUNDS.contains(&said.as_str())
        });
        out.push_str(before);
        rest = if is {
            leave(&mut out, &inner[end.unwrap_or(0) + close.len_utf8()..])
        } else if note {
            // a note itself is never said; what is sung between two is
            leave(&mut out, inner)
        } else {
            out.push(open);
            inner
        };
    }
    out.push_str(rest);
    if out.len() == text.len() { out } else { out.trim().to_string() }
}

// one space where the mark stood between two, and none before what ends a sentence
fn leave<'a>(out: &mut String, after: &'a str) -> &'a str {
    let next = after.trim_start_matches(' ');
    if out.is_empty() || out.ends_with(' ') {
        if next.starts_with(['.', ',', '?', '!']) && !out.trim_end().is_empty() {
            out.truncate(out.trim_end().len());
        }
        return next;
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_said_is_taken_out() {
        for (heard, said) in [
            ("[BLANK_AUDIO]", ""),
            (" [BLANK_AUDIO] ", ""),
            ("[ Silence ]", ""),
            ("(music)", ""),
            ("(Upbeat music)", ""),
            ("*coughs*", ""),
            ("\u{266a}\u{266a}", ""),
            ("Bring the book. [BLANK_AUDIO]", "Bring the book."),
            ("Bring [inaudible] the book.", "Bring the book."),
            ("Bring the book (coughs).", "Bring the book."),
            ("[Music] Come at nine [BLANK_AUDIO] and stay.", "Come at nine and stay."),
            ("\u{266a} Row your boat \u{266a}", "Row your boat"),
        ] {
            assert_eq!(without(heard), said, "{heard:?}");
        }
    }

    #[test]
    fn what_a_person_puts_in_brackets_stays_as_it_is() {
        for said in [
            "", "Come at nine.", "The list[0] and f(x) are fine.", "Ship it (by Friday).", "[TODO] ask Anna", "2 * 3 * 4", "an open [ bracket",
            "He calls it \"blank audio\".", "music and applause", "Press play (pause) here", " two  spaces ", "caf\u{e9} (\u{6771}\u{4eac})",
        ] {
            assert_eq!(without(said), said);
        }
    }
}
