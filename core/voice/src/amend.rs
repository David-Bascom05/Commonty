//! What a person takes back while they speak: "on Wednesday, no wait, Thursday" is written "on Thursday" (docs/design/dictation.md,
//! Clean-up and commands). By rule and at once, since the text is typed before any model has read it; so only where it is plain what is
//! taken back: a day, a month or a number for another of its kind, or what is said again from the same small word ("to Anna, no wait, to
//! Ben"). In any other place the words stay as they were said. English only.

/// A word as it stands in the text, and as it is compared: lower case, without the marks around it.
struct Word<'a> {
    from: usize,
    to: usize,
    shown: &'a str,
    bare: String,
}

impl Word<'_> {
    /// The marks after it
    fn marks(&self) -> &str {
        &self.shown[self.shown.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '%').len()..]
    }
    fn pauses(&self) -> bool {
        self.marks().chars().any(|c| matches!(c, ',' | ';' | ':' | '.' | '…' | '-' | '–' | '—'))
    }
    fn ends_sentence(&self) -> bool {
        self.marks().contains(['.', '?', '!', '…'])
    }
}

/// Said to take something back, whatever follows; and what may be said for other reasons too, which must stand between two pauses.
const PLAIN: &[&str] = &["no wait", "wait no", "no sorry", "sorry no", "or rather", "no i mean", "sorry i mean", "no actually", "actually no", "no make that", "no make it"];
const MAYBE: &[&str] = &["no", "sorry", "i mean", "actually"];
/// "no wait, make it four"
const LED_BY: &[&str] = &["make it", "make that", "i mean", "i meant"];

/// Words that a part of a sentence begins with: said again, the part is said again
const AGAIN: &[&str] = &["to", "at", "on", "in", "from", "for", "with", "by", "the", "a", "an", "my", "your", "his", "her", "our", "their", "until", "before", "after"];

/// After these the sentence went on: "not on Monday, no wait, Tuesday is fine"
const GOES_ON: &[&str] = &[
    "is", "was", "are", "were", "will", "would", "can", "could", "might", "may", "should", "has", "had", "have", "works", "work", "suits", "seems", "isn't", "wasn't", "won't", "can't", "doesn't", "does", "did", "i", "we", "you",
    "he", "she", "they", "it", "it's", "that's",
];

const DAYS: &[&str] = &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "today", "tomorrow", "tonight", "yesterday"];
const MONTHS: &[&str] = &["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
// "one" is as often no number: "this one"
const NUMBERS: &[&str] = &[
    "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty",
    "seventy", "eighty", "ninety", "hundred", "thousand", "million",
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Day,
    Month,
    Number,
}

fn kind(word: &str) -> Option<Kind> {
    if DAYS.contains(&word) {
        return Some(Kind::Day);
    }
    if MONTHS.contains(&word) {
        return Some(Kind::Month);
    }
    let digits = word.trim_start_matches(['$', '€', '£']).trim_end_matches('%');
    let written = digits.starts_with(|c: char| c.is_ascii_digit()) && digits.ends_with(|c: char| c.is_ascii_digit()) && digits.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ':'));
    // "twenty-five"
    let spoken = word.split('-').next().is_some_and(|w| NUMBERS.contains(&w));
    (written || spoken).then_some(Kind::Number)
}

/// How many words from `i` are one thing of its kind: "twenty five"
fn thing(words: &[Word], i: usize) -> Option<(Kind, usize)> {
    let k = kind(&words.get(i)?.bare)?;
    let mut n = 1;
    if k == Kind::Number {
        while !words[i + n - 1].pauses() && words.get(i + n).is_some_and(|w| NUMBERS.contains(&w.bare.as_str())) {
            n += 1;
        }
    }
    Some((k, n))
}

fn words(text: &str) -> Vec<Word<'_>> {
    text.split_whitespace()
        .map(|shown| {
            let from = shown.as_ptr() as usize - text.as_ptr() as usize;
            let bare = shown.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '$' | '€' | '£' | '%'));
            Word { from, to: from + shown.len(), shown, bare: bare.to_lowercase().replace('\u{2019}', "'") }
        })
        .collect()
}

/// How many words from `i` say one of `phrases`; the longest.
fn says(words: &[Word], i: usize, phrases: &[&str]) -> usize {
    let one = |p: &&str| {
        let n = p.split(' ').count();
        (i + n <= words.len() && p.split(' ').zip(&words[i..]).all(|(a, b)| a == b.bare)).then_some(n)
    };
    phrases.iter().filter_map(one).max().unwrap_or(0)
}

/// How far back what is taken back may lie
const BACK: usize = 5;

/// The text with the first thing in it that is taken back left out; none: nothing is.
fn once(text: &str) -> Option<String> {
    let words = words(text);
    for i in 1..words.len() {
        let plain = says(&words, i, PLAIN);
        let n = if plain > 0 { plain } else { says(&words, i, MAYBE) };
        if n == 0 || words[i - 1].marks().contains(['?', '!']) {
            continue;
        }
        // "or rather" is said for nothing else, and written without a comma
        let paused = words[i - 1].pauses() || says(&words, i, &["or rather"]) > 0;
        // one that may mean something else stands apart, inside the sentence: "Wednesday, no, Thursday"
        if plain == 0 && !(paused && words[i + n - 1].pauses() && !(words[i - 1].marks() == ".")) {
            continue;
        }
        let new = i + n + says(&words, i + n, LED_BY);
        // back to where the sentence began, before the mark
        let first = (i.saturating_sub(BACK)..i - 1).rev().find(|k| words[*k].ends_sentence()).map_or(i.saturating_sub(BACK), |k| k + 1);
        let done = (words.get(new).is_some()).then(|| of_a_kind(text, &words, first, i, new, paused).or_else(|| (plain > 0 && paused).then(|| again(text, &words, first, i, new)).flatten())).flatten();
        if done.is_some() {
            return done;
        }
    }
    None
}

/// "on Wednesday at five, no wait, Thursday"
fn of_a_kind(text: &str, words: &[Word], first: usize, mark: usize, new: usize, paused: bool) -> Option<String> {
    let (kind, n) = thing(words, new)?;
    let (old, len) = (first..mark).rev().find_map(|k| {
        let (is, len) = thing(words, k)?;
        // the whole of it: "twenty five" from its first word
        let begins = k == first || thing(words, k - 1).is_none_or(|(before, n)| before != kind || n == 1);
        (is == kind && begins && k + len <= mark).then_some((k, len))
    })?;
    let (last, next) = (&words[new + n - 1], words.get(new + n));
    if !last.pauses() && next.is_some_and(|w| GOES_ON.contains(&w.bare.as_str())) {
        return None;
    }
    let between = &words[old + len..mark];
    if between.is_empty() {
        return Some(join(text, &words[old], words[new].from));
    }
    // "no wait" may stand in a sentence for itself: "on Monday there was no wait Tuesday"
    if !paused {
        return None;
    }
    // "five boxes, no wait, six boxes"
    if next.is_some_and(|w| !last.pauses() && w.bare == between[0].bare) {
        return Some(join(text, &words[old], words[new].from));
    }
    // nothing more is said: it goes into the old one's place, with the mark after it at the end
    if next.is_some() && !last.pauses() {
        return None;
    }
    let shown = &text[words[new].from..last.to - last.marks().len()];
    let kept = &text[words[old + len - 1].to - words[old + len - 1].marks().len()..words[mark - 1].to - words[mark - 1].marks().len()];
    Some(format!("{}{shown}{kept}{}{}", &text[..words[old].from], last.marks(), &text[last.to..]))
}

/// "to Anna, no wait, to Ben"
fn again(text: &str, words: &[Word], first: usize, mark: usize, new: usize) -> Option<String> {
    let word = &words[new];
    if !AGAIN.contains(&word.bare.as_str()) || word.pauses() || new + 1 >= words.len() {
        return None;
    }
    let old = (first..mark - 1).rev().find(|k| words[*k].bare == word.bare)?;
    // the word itself stays as it stood there: "No wait. The other one" begins no sentence now
    Some(format!("{}{}", &text[..words[old].to], &text[word.to..]))
}

/// The text without what stands from `old` up to `from`. What stood at the beginning of the sentence begins with a capital again.
fn join(text: &str, old: &Word, from: usize) -> String {
    let (before, after) = (&text[..old.from], &text[from..]);
    let begins = before.trim_end().is_empty() || before.trim_end().ends_with(['.', '?', '!']);
    let mut rest = after.chars();
    match rest.next() {
        Some(c) if begins && c.is_lowercase() && old.shown.starts_with(char::is_uppercase) => format!("{before}{}{}", c.to_uppercase(), rest.as_str()),
        _ => format!("{before}{after}"),
    }
}

/// What was said, without what the person took back. Each time a word or more goes, so it ends.
pub fn amend(text: &str) -> String {
    let mut text = text.to_string();
    while let Some(shorter) = once(&text) {
        text = shorter;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::amend;

    #[test]
    fn a_day_a_month_or_a_number_takes_the_place_of_the_one_before() {
        for (said, written) in [
            ("Let's meet on Wednesday, no wait, Thursday.", "Let's meet on Thursday."),
            ("Let's meet on Wednesday. No, wait, Thursday.", "Let's meet on Thursday."),
            ("Let's meet on Wednesday, no, Thursday at five.", "Let's meet on Thursday at five."),
            ("let's meet on tuesday no wait wednesday at three", "let's meet on wednesday at three"),
            ("Come on Wednesday at five, no wait, Thursday.", "Come on Thursday at five."),
            ("Come on Wednesday at five, no wait, Thursday at six.", "Come on Thursday at six."),
            ("It costs 20, sorry, 25 euros.", "It costs 25 euros."),
            ("I need five boxes, no wait, six boxes.", "I need six boxes."),
            ("We are twenty five, no wait, twenty six people.", "We are twenty six people."),
            ("Meet me at 3:30, no wait, make it 4:15.", "Meet me at 4:15."),
            ("She was born in March, or rather, April.", "She was born in April."),
            ("Tuesday, no wait, wednesday is not what I", "Tuesday, no wait, wednesday is not what I"),
            ("Tomorrow, no wait, today at noon.", "Today at noon."),
            ("On Monday, no wait, Tuesday, no wait, Friday.", "On Friday."),
        ] {
            assert_eq!(amend(said), written, "{said}");
        }
    }

    #[test]
    fn a_part_that_is_said_again_takes_the_place_of_the_first() {
        for (said, written) in [
            ("Send it to Anna, no wait, to Ben.", "Send it to Ben."),
            ("Give the keys to the guard. No wait. The driver.", "Give the keys to the driver."),
            ("Put it on the second shelf, or rather, on the third.", "Put it on the third."),
        ] {
            assert_eq!(amend(said), written, "{said}");
        }
    }

    // as Whisper small and base wrote these when they were spoken
    #[test]
    fn as_a_recogniser_writes_it() {
        for (said, written) in [
            ("Let's meet on Wednesday, no wait Thursday", "Let's meet on Thursday"),
            ("Send it to Anna, no wait! To Ben!", "Send it to Ben!"),
            ("The report is due on Friday, sorry, Monday at noon.", "The report is due on Monday at noon."),
            ("She was born in March or rather in April.", "She was born in April."),
            ("It costs $20, no wait, make it $30", "It costs $30"),
            // a question and its answer, it may be
            ("Can you come at 3? No, 4 o'clock.", "Can you come at 3? No, 4 o'clock."),
        ] {
            assert_eq!(amend(said), written, "{said}");
        }
    }

    #[test]
    fn what_may_mean_something_else_stays() {
        for said in [
            "There was no wait at the airport.",
            "At noon there was no wait at the gate.",
            "On Monday there was no wait, Tuesday was worse.",
            "Is it Monday? No, Tuesday.",
            "No Monday, no Tuesday, no Wednesday.",
            "I can't on Monday, no wait, Tuesday is fine.",
            "It is not Monday. No, Tuesday is right.",
            "Three people came, sorry, I was late.",
            "I actually need two of the five.",
            "This one, no wait, that one.",
            "I bought two apples, actually, and three pears.",
            "Bring the red one, no, the blue one.",
            "No, wait for me on Thursday.",
            "I told him no. Wait, on Friday I did.",
            "no wait",
            "Thursday, no wait",
            "",
            "我们周三，不对，周四见。",
        ] {
            assert_eq!(amend(said), said);
        }
    }

    #[test]
    fn it_ends_and_keeps_to_whole_characters_whatever_is_said() {
        let bits = ["Monday,", "no", "wait,", "to", "5,", "é…", "“two”", "make", "it", "会，", "the", "sorry,", "%", "twenty", "—"];
        let mut seed = 7usize;
        for _ in 0..20_000 {
            let mut said = vec![];
            for _ in 0..12 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                said.push(bits[(seed >> 33) % bits.len()]);
            }
            let said = said.join(" ");
            assert!(amend(&said).len() <= said.len() + 4, "{said}");
        }
    }
}
