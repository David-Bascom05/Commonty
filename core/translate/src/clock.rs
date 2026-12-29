//! Times of day as people say them, written as a clock shows them before the
//! model gets them: it reads "ten to eight" as ten o'clock and eight. What the
//! person sees of their own words stays as it was said
use std::borrow::Cow;

/// `text` with such times in digits. Unless `last`, one that may only have begun
/// at its end ("at ten", then "to eight") is left off with what follows: half
/// of it translated would be another time
pub fn told(text: &str, last: bool) -> Cow<'_, str> {
    let mut out = String::new();
    let mut from = 0;
    let words = words(text);
    let mut skip = 0;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        let found = match words.binary_search_by_key(&at, |w| w.at) {
            Ok(w) if c.is_ascii() => english(text, &words, w),
            _ => chinese(text, at),
        };
        match found {
            Found::Time { end, hour, minute } => {
                out += &text[from..at];
                out += &format!("{hour}:{minute:02}");
                (from, skip) = (end, end);
            }
            Found::Begun if !last => {
                out += &text[from..at];
                return Cow::Owned(out.trim_end().into());
            }
            _ => {}
        }
    }
    if from == 0 {
        return Cow::Borrowed(text);
    }
    out += &text[from..];
    Cow::Owned(out)
}

#[derive(Debug, PartialEq)]
enum Found {
    No,
    /// the text ends before it is sure
    Begun,
    Time { end: usize, hour: u32, minute: u32 },
}

fn before(end: usize, hour: u32, minutes: u32) -> Found {
    let hour = match hour {
        1 => 12,
        0 => 23,
        h => h - 1,
    };
    Found::Time { end, hour, minute: 60 - minutes }
}

struct Word<'a> {
    at: usize,
    end: usize,
    is: &'a str,
    /// a comma or a stop stands before it
    apart: bool,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut out: Vec<Word> = Vec::new();
    let mut open = None;
    let part = |c: char| c.is_ascii_alphanumeric() || c == '\'' || c == '’';
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (open, part(c)) {
            (None, true) => open = Some(at),
            (Some(from), false) => {
                let between = &text[out.last().map_or(0, |w| w.end)..from];
                out.push(Word { at: from, end: at, is: &text[from..at], apart: !between.chars().all(|c| c.is_whitespace() || c == '-') });
                open = None;
            }
            _ => {}
        }
    }
    out
}

const NUMBERS: [&str; 13] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];

/// Before "ten to eight" one of these says that it is a time, not a range
const AT: [&str; 11] = ["at", "by", "until", "till", "before", "to", "it's", "it’s", "its", "since", "after"];
/// May stand between the two
const NEARLY: [&str; 6] = ["almost", "nearly", "exactly", "already", "just", "about"];
/// What is given to somebody, or added to something, is no time
const GIVES: [&str; 12] = ["give", "gave", "gives", "given", "add", "added", "pay", "paid", "lend", "lent", "donated", "sold"];
/// What may follow a time. Any other word may be what there are ten to twelve of
const FOLLOWS: [&str; 43] = [
    "o'clock", "o’clock", "in", "am", "pm", "a", "p", "on", "at", "tomorrow", "today", "tonight", "yesterday", "please", "and", "or", "so", "but", "because", "when", "until", "till", "sharp", "every", "this", "if",
    "then", "we", "i", "he", "she", "they", "you", "it", "the", "is", "was", "with", "already", "now", "ok", "okay", "next",
];

fn one_of(list: &[&str], word: &str) -> bool {
    list.iter().any(|w| w.eq_ignore_ascii_case(word))
}

fn number(word: &str) -> Option<u32> {
    NUMBERS.iter().position(|n| n.eq_ignore_ascii_case(word)).map(|n| n as u32).or_else(|| word.parse().ok())
}

// a time that begins with word `i`
fn english(text: &str, words: &[Word], i: usize) -> Found {
    // the next word of the same phrase; none, and the text ends: it may go on
    let next = |k: usize| words.get(k).filter(|w| !w.apart);
    let open = |k: usize| if k == words.len() && text[words[k - 1].end..].trim().is_empty() { Found::Begun } else { Found::No };
    let is = |k: usize, what: &str| next(k).is_some_and(|w| w.is.eq_ignore_ascii_case(what));
    let mut back = i;
    let mut prior = || {
        back = back.checked_sub(1).filter(|_| !words[back].apart)?;
        Some(words[back].is)
    };
    let mut said = prior();
    if said.is_some_and(|w| one_of(&GIVES, w)) {
        return Found::No;
    }
    if said.is_some_and(|w| one_of(&NEARLY, w)) {
        said = prior();
    }
    let timely = match said {
        Some("is" | "Is") => prior().is_some_and(|w| one_of(&["it", "time", "that"], w)),
        // ("is it ten to eight")
        Some(w) if w.eq_ignore_ascii_case("it") => prior().is_some_and(|w| one_of(&["is", "was"], w)),
        Some(w) => one_of(&AT, w),
        None => false,
    };
    let mut k = i;
    let word = words[i].is;
    // `sure`: said of nothing but a time, or almost
    let (minutes, mut sure) = if word.eq_ignore_ascii_case("half") {
        if next(i + 1).is_none() {
            return open(i + 1);
        }
        if !is(i + 1, "past") {
            return Found::No;
        }
        (30, true)
    } else if word.eq_ignore_ascii_case("quarter") || (word.eq_ignore_ascii_case("a") && is(i + 1, "quarter")) {
        if word.len() == 1 {
            k += 1;
        } else if !timely && i > 0 {
            return Found::No;
        }
        (15, true)
    } else {
        let mut n = if word.eq_ignore_ascii_case("twenty") { 20 } else { number(word).filter(|n| (1..60).contains(n)).unwrap_or(0) };
        if n == 0 {
            return Found::No;
        }
        if n == 20 && word.len() > 2 {
            if let Some(ones) = next(i + 1).and_then(|w| number(w.is)).filter(|n| (1..10).contains(n)) {
                n += ones;
                k += 1;
            }
        }
        (n, false)
    };
    if is(k + 1, "minutes") || is(k + 1, "minute") {
        k += 1;
        sure = true;
    }
    if !sure && !timely && !is(k + 1, "past") {
        return Found::No;
    }
    let Some(way) = next(k + 1) else { return open(k + 1) };
    let to = way.is.eq_ignore_ascii_case("to");
    let past = way.is.eq_ignore_ascii_case("past");
    if !(to && minutes != 30 || past || way.is.eq_ignore_ascii_case("after") && timely) {
        return Found::No;
    }
    let Some(hour) = next(k + 2) else { return open(k + 2) };
    let mut end = hour.end;
    let Some(hour) = number(hour.is).filter(|h| (1..=12).contains(h)) else { return Found::No };
    // 8:30, 8.5, 8%: not an hour alone
    let mut after = text[end..].chars();
    if matches!(after.next(), Some(':' | '%' | '€' | '$')) || (text[end..].starts_with(['.', ',']) && after.next().is_some_and(|c| c.is_ascii_digit())) {
        return Found::No;
    }
    match next(k + 3) {
        Some(w) if one_of(&["o'clock", "o’clock"], w.is) => end = w.end,
        // (the score is five to three for us)
        Some(w) if w.is.eq_ignore_ascii_case("for") && sure => {}
        Some(w) if minutes == 30 || one_of(&FOLLOWS, w.is) || w.is.to_ascii_lowercase().ends_with("day") => {}
        Some(_) => return Found::No,
        None => {}
    }
    if to {
        before(end, hour, minutes)
    } else {
        Found::Time { end, hour, minute: minutes }
    }
}

// a number at the start of `s`, in digits or in Chinese: it, and its length
fn counted(s: &str) -> Option<(u32, usize)> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        return s[..digits].parse().ok().map(|n| (n, digits));
    }
    let (mut n, mut ones, mut len) = (0, None, 0);
    for c in s.chars() {
        match "零一二三四五六七八九".chars().position(|d| d == c).or((c == '两').then_some(2)) {
            Some(d) => ones = Some(d as u32),
            None if c == '十' && n == 0 => {
                n = ones.unwrap_or(1) * 10;
                ones = None;
            }
            None => break,
        }
        len += c.len_utf8();
    }
    (len > 0).then(|| (n + ones.unwrap_or(0), len))
}

// a time that begins at `at`
fn chinese(text: &str, at: usize) -> Found {
    let s = &text[at..];
    let behind = text[..at].chars().next_back();
    if behind.is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '：' | '第') || counted(c.encode_utf8(&mut [0; 4])).is_some()) {
        return Found::No;
    }
    let past = |len: usize, more: &[&str]| more.iter().find(|m| s[len..].starts_with(**m)).map_or(len, |m| len + m.len());
    // how many minutes are lacking: from `s[len..]`, after 差
    let lacks = |len: usize| -> Result<(u32, usize), Found> {
        if s.len() == len {
            return Err(Found::Begun);
        }
        if s[len..].starts_with("一刻") {
            return Ok((15, past(len + "一刻".len(), &["钟"])));
        }
        let Some((n, long)) = counted(&s[len..]) else { return Err(Found::No) };
        let len = len + long;
        if s.len() == len {
            return Err(Found::Begun);
        }
        if !s[len..].starts_with('分') || !(1..60).contains(&n) {
            return Err(Found::No);
        }
        Ok((n, past(len, &["分钟", "分"])))
    };
    // 差五分九点
    if s.starts_with('差') {
        let (minutes, len) = match lacks('差'.len_utf8()) {
            Ok(it) => it,
            Err(e) => return e,
        };
        if s.len() == len {
            return Found::Begun;
        }
        let Some((hour, long)) = counted(&s[len..]).filter(|(h, _)| *h <= 24) else { return Found::No };
        let len = len + long;
        if s.len() == len {
            return Found::Begun;
        }
        return if s[len..].starts_with('点') { before(at + past(len, &["点钟", "点整", "点"]), hour, minutes) } else { Found::No };
    }
    let Some((hour, len)) = counted(s).filter(|(h, _)| *h <= 24) else { return Found::No };
    if s.len() == len {
        return Found::Begun;
    }
    if !s[len..].starts_with('点') {
        return Found::No;
    }
    let len = past(len, &["点钟", "点"]);
    let rest = &s[len..];
    if rest.is_empty() {
        return Found::Begun;
    }
    // 八点差十分
    if rest.starts_with('差') {
        return match lacks(len + '差'.len_utf8()) {
            Ok((minutes, len)) => before(at + len, hour, minutes),
            Err(e) => e,
        };
    }
    // 三点一刻
    for (said, minute) in [("一刻", 15), ("三刻", 45)] {
        if rest.starts_with(said) {
            return Found::Time { end: at + past(len + said.len(), &["钟"]), hour, minute };
        }
    }
    if ["一", "三", "过"].contains(&rest) {
        return Found::Begun;
    }
    // 七点过五分
    if rest.starts_with('过') {
        return match lacks(len + '过'.len_utf8()) {
            Ok((minute, len)) => Found::Time { end: at + len, hour, minute },
            Err(e) => e,
        };
    }
    Found::No
}

#[cfg(test)]
mod tests {
    use super::told;

    #[test]
    fn a_time_is_written_as_a_clock_shows_it() {
        for (said, clock) in [
            ("Breakfast is at ten to eight.", "Breakfast is at 7:50."),
            ("At a quarter to six, please.", "At 5:45, please."),
            ("A quarter past two in the afternoon", "2:15 in the afternoon"),
            ("Come at twenty-five to four or at half past five.", "Come at 3:35 or at 5:30."),
            ("It's almost five to one, let's go", "It's almost 12:55, let's go"),
            ("The train leaves at twenty past nine.", "The train leaves at 9:20."),
            ("It was moved to twenty to three.", "It was moved to 2:40."),
            ("From half past seven until ten to nine", "From 7:30 until 8:50"),
            ("ten minutes to eight o'clock on Monday", "7:50 on Monday"),
            ("at 10 to 8 tomorrow", "at 7:50 tomorrow"),
            ("Is it ten past ten?", "Is it 10:10?"),
            ("at five past seven", "at 7:05"),
            ("早餐八点差十分开始。", "早餐7:50开始。"),
            ("六点差一刻，请。", "5:45，请。"),
            ("火车差五分九点开。", "火车8:55开。"),
            ("我们的航班是一点差十分钟。", "我们的航班是12:50。"),
            ("下午三点一刻或者六点三刻", "下午3:15或者6:45"),
            ("早上七点过五分到，十二点差二十五分走", "早上7:05到，11:35走"),
            ("明天差一刻8点出发", "明天7:45出发"),
        ] {
            assert_eq!(told(said, true), clock);
        }
    }

    #[test]
    fn what_only_looks_like_a_time_stays() {
        for said in [
            "The museum is open ten to eight.",
            "We are open from ten to eight.",
            "It takes five to ten minutes.",
            "It costs five to seven euros at five to seven places.",
            "The score is five to three for us.",
            "There were ten to twelve people at the table.",
            "He came at ten, to eight of us it was late.",
            "Do you have a quarter for the machine?",
            "I gave a quarter to six children.",
            "I gave a quarter to one.",
            "Add a quarter to one cup of milk.",
            "Sales grew in the last quarter.",
            "The first quarter to end with a loss was in 2019.",
            "half of it", "at ten to 8:30", "at 5 to 10%", "ten to one odds", "It's ten to one hundred",
            "¿A las diez?", "555-0134",
            "这次考试我差五分及格。", "我一刻也不能等。", "还差十分钟。", "这两个孩子差一岁。", "买三点东西就走。",
            "七点半", "十点二十五", "第三点一刻不停", "三点五分", "差五分",
        ] {
            assert_eq!(told(said, true), said);
        }
    }

    #[test]
    fn a_time_that_may_only_have_begun_waits_for_its_end() {
        for (said, sure) in [
            ("The train leaves at ten", "The train leaves at"),
            ("The train leaves at ten to", "The train leaves at"),
            ("The train leaves at ten to eight", "The train leaves at 7:50"),
            ("Come at a quarter", "Come at"),
            ("Come at half past", "Come at"),
            ("Come at ten.", "Come at ten."),
            ("We are ten", "We are ten"),
            ("早餐八点", "早餐"),
            ("现在是凌晨四", "现在是凌晨"),
            ("现在是凌晨四个", "现在是凌晨四个"),
            ("早餐八点差十", "早餐"),
            ("早餐八点差十分", "早餐7:50"),
            ("早餐八点开", "早餐八点开"),
            ("火车差五分九", "火车"),
        ] {
            assert_eq!(told(said, false), sure);
        }
        assert_eq!(told("The train leaves at ten", true), "The train leaves at ten");
    }

    #[test]
    fn no_text_breaks_it() {
        let parts = ["a", "quarter", "to", "ten", "half", "past", "差", "一刻", "点", "八", "十", "分", " ", "-", ",", "。", "é", "9", "’", "minutes", "过"];
        for i in 0..parts.len().pow(4) {
            let s: String = (0..4).map(|k| parts[i / parts.len().pow(k) % parts.len()]).collect();
            let _ = (told(&s, true), told(&s, false));
        }
    }
}
