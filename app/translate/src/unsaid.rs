//! What the voice need not say. The screen keeps every word; of what is
//! spoken, only this is left out, and nothing that means something:
//! sounds of thinking, "you know" and "I mean" set off by commas, and words
//! said twice in a row. "It is" is said as "it's". Numbers and negations stay
//! as they are.
use commonty_translate::Lang;

const SOUNDS: [&str; 7] = ["um", "umm", "uh", "erm", "er", "hm", "hmm"];
const HAN_SOUNDS: [char; 5] = ['嗯', '呃', '唔', '啊', '哦'];
/// Said twice they mean more, or are two of something
const COUNTED: [&str; 30] = [
    "no", "not", "never", "very", "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    "hundred", "thousand", "million", "double", "half",
];
const HAN_COUNTED: &str = "不没无未别非很〇零一二两三四五六七八九十百千万亿半";
/// Where "it is" begins a clause, and is not its end ("what it is")
const BEFORE_CLAUSE: [&str; 9] = ["and", "but", "so", "because", "that", "if", "then", "think", "when"];
const SHORT: [(&str, &str, &str); 14] = [
    ("it", "is", "it's"), ("that", "is", "that's"), ("there", "is", "there's"), ("he", "is", "he's"), ("she", "is", "she's"), ("we", "are", "we're"), ("you", "are", "you're"), ("they", "are", "they're"),
    ("i", "am", "I'm"), ("i", "will", "I'll"), ("we", "will", "we'll"), ("you", "will", "you'll"), ("they", "will", "they'll"), ("it", "will", "it'll"),
];
/// The longest run of words looked for twice
const RUN: usize = 6;

/// `text` as it is said
pub fn said(text: &str, lang: Lang) -> String {
    match lang {
        Lang::En => english(text),
        Lang::Zh => mandarin(text),
    }
}

/// Whether there is anything in `text` to say
pub fn something(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn mark(c: char) -> bool {
    ",.!?;:…，。！？；：、".contains(c)
}

fn stop(c: char) -> bool {
    ".!?。！？".contains(c)
}

fn ends(word: &str) -> bool {
    word.ends_with(mark)
}

fn key(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

// a sentence whose last word is left out still ends
fn pass_on_end(kept: &mut String, from: &str) {
    if let Some(end) = from.chars().last().filter(|&c| stop(c)) {
        if !kept.ends_with(stop) && !kept.is_empty() {
            kept.truncate(kept.trim_end_matches(mark).len());
            kept.push(end);
        }
    }
}

fn english(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let keys: Vec<String> = words.iter().map(|w| key(w)).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        let number_before = i > 0 && keys[i - 1].ends_with(|c: char| c.is_ascii_digit());
        // "ER" is a place, "um" is not
        let sound = SOUNDS.contains(&keys[i].as_str()) && !(words[i].len() > 1 && keys[i].to_uppercase() == words[i].trim_matches(|c: char| !c.is_alphanumeric())) && !number_before;
        if sound {
            pass_on_end(&mut out, words[i]);
            i += 1;
            continue;
        }
        let apart = i > 0 && ends(words[i - 1]);
        if i + 1 < words.len() && words[i + 1].ends_with(',') && !ends(words[i]) {
            // "Do you know, ..." asks: only after a mark, or where a sentence begins
            let begins = apart || words[i].starts_with('Y');
            if (begins && keys[i] == "you" && keys[i + 1] == "know") || (apart && keys[i] == "i" && keys[i + 1] == "mean") {
                i += 2;
                continue;
            }
        }
        // the first of two that are the same, with a mark between them
        let twice = (1..=RUN).find(|&n| {
            i + 2 * n <= words.len()
                && ends(words[i + n - 1])
                && !words[i + n - 1].ends_with(stop)
                && !words[i..i + n - 1].iter().any(|w| ends(w))
                && keys[i..i + n] == keys[i + n..i + 2 * n]
                && !keys[i..i + n].iter().any(|k| k.is_empty() || COUNTED.contains(&k.as_str()) || k.contains(|c: char| c.is_ascii_digit()))
        });
        if let Some(n) = twice {
            i += n;
            continue;
        }
        out.push(' ');
        let clause = if i == 0 { words[i].starts_with(char::is_uppercase) && keys[i] != "i" } else { apart || BEFORE_CLAUSE.contains(&keys[i - 1].as_str()) };
        let short = SHORT.iter().find(|s| clause && i + 2 < words.len() && words[i].to_lowercase() == s.0 && words[i + 1] == s.1);
        if let Some(s) = short {
            out.push_str(s.2);
            i += 2;
        } else {
            out.push_str(words[i]);
            i += 1;
        }
    }
    out
}

fn mandarin(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let edge = |i: usize| chars.get(i).is_none_or(|&c| mark(c) || c.is_whitespace());
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if i == 0 || edge(i - 1) {
            // a sound of thinking between two marks, and the marks after it
            let sounds = chars[i..].iter().take_while(|c| HAN_SOUNDS.contains(c)).count();
            if sounds > 0 && edge(i + sounds) {
                let marks = chars[i + sounds..].iter().take_while(|&&c| mark(c)).count();
                let end: String = chars[i + sounds..i + sounds + marks].iter().collect();
                pass_on_end(&mut out, &end);
                i += sounds + marks;
                continue;
            }
            let run = chars[i..].iter().take_while(|&&c| !mark(c) && !c.is_whitespace()).count();
            let marks = chars[i + run..].iter().take_while(|&&c| mark(c)).count();
            let (this, next) = (&chars[i..i + run], &chars[i + run + marks..]);
            let counted = |c: &char| HAN_COUNTED.contains(*c) || c.is_ascii_digit();
            if run > 1 && marks > 0 && !chars[i + run..i + run + marks].iter().any(|&c| stop(c)) && next.starts_with(this) && !this.iter().any(counted) {
                i += run + marks;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_means_nothing_is_not_said() {
        for (whole, short) in [
            ("Um, we need, uh, a plan.", " we need, a plan."),
            ("We went there, um. Then we left.", " We went there. Then we left."),
            ("You know, it is about, you know, money.", " it's about, money."),
            ("Well, I mean, that is not safe.", " Well, that's not safe."),
            ("Then we, we go home.", " Then we go home."),
            ("In this group, in this group everyone helps.", " in this group everyone helps."),
        ] {
            assert_eq!(said(whole, Lang::En), short);
        }
        for (whole, short) in [("嗯，好的。呃……我们走吧。", "好的。我们走吧。"), ("我们，我们走吧，嗯。", "我们走吧。"), ("这个问题，这个问题很大。", "这个问题很大。")] {
            assert_eq!(said(whole, Lang::Zh), short);
        }
    }

    #[test]
    fn what_means_something_is_said() {
        for whole in [
            " No, no, not that one.",
            " Call five, five, three.",
            " It costs 5, 5 euros.",
            " There were serious accidents, many accidents.",
            " Do you know, does he come?",
            " I know what it is and who they are now.",
            " We cannot go; it does not work.",
            " Anna is in the ER, waiting.",
            " Tom, Anna and Tom's son.",
            " It was good. It was good for all.",
            " know, that he left.",
        ] {
            assert_eq!(said(whole, Lang::En), whole);
        }
        for whole in ["不，不要去。", "三百，三百块。", "好啊，走吧。", "慢慢走。", "金额，很大。", "不行，不行。"] {
            assert_eq!(said(whole, Lang::Zh), whole);
        }
    }

    #[test]
    fn a_piece_of_sounds_alone_is_nothing_to_say() {
        for (text, lang) in [("Um, uh.", Lang::En), (" , uh", Lang::En), ("嗯。", Lang::Zh), ("", Lang::En)] {
            assert!(!something(&said(text, lang)), "{text}");
        }
        assert!(something(&said("Um, yes.", Lang::En)));
    }
}
