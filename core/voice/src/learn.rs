//! What a person's own correction of a dictation may teach (docs/design/dictation.md, Vocabulary and corrections): the few words that
//! were written for words that sound like them. It only finds what to ask; nothing is learnt without the person's yes.

use serde::Serialize;

use crate::text::{is_cjk, levenshtein, soundex};
use crate::vocab::{Vocabulary, norm};

/// Always write `written` for `heard`?
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Pair {
    pub heard: String,
    pub written: String,
    /// `heard` is all words that are said every day, so that many a later sentence would change
    pub everyday: bool,
}

/// More changed places than this is a text written anew, not one put right
const PLACES: usize = 3;
/// Words between the first and the last change
const SPAN: usize = 80;
/// Words on either side of a pair
const WORDS: usize = 4;
/// A text of so many words is looked for in a dictation; a longer one is compared as a whole
const FEW: usize = 12;
/// As the settings page takes them
pub const LONGEST: usize = 80;

// Said every day. Between two of these it is the sentence that decides ("there", "their"), never a rule
const EVERYDAY: &str = "a able about above accept across add affect after again against age ago air aisle all allow allowed almost alone along already also \
always am among an and another answer any anyone anything are area arm around as ask at ate aunt away back bad bare base be bear beat became because become bed been \
before began begin behind being believe below best better between big bit blew blue board body book bored both bought bowl box boy brake bread break bring brought build built \
business but buy by bye call called came can cannot car care carry case caught cell cent change check child children choose chose city class clear close clothes cold come comes \
coming company complete could country course cup cut date day days dear deal deer did die different do does doing done door down draw drew drive drove due during dye each early eat effect \
eight either else end enough even evening ever every everyone everything example except eye face fact fair fall family far fare fast father feel feet fell felt few find \
fine fire first five flew floor flour flower fly follow food foot for form forth forty forward found four fourth free friend friends from front full gave get getting girl give given \
glad go goes going gone good got grate great group grow guess guest had hair half hall hand happen happened happy hard has have having he hear heard heart hello help her here \
hers herself hi high him himself his hold hole home hope hot hour hours house how however hundred i idea if important in inside instead into is it its itself job just keep \
kept kind knew know known land large last late later lead learn least leave led left less let letter life light like line list little live long look looking lose loose lost lot \
love low made mail main make making male man many may maybe me mean meat meet meeting men met might mile mind mine minute minutes miss missed mist money month months more \
morning most mother move much must my myself name near need never new news next nice night nine no none nor north not note nothing now number of off office often \
oh ok okay old on once one only open or order other our ours out over own page paid pair part past passed pay peace people person phone piece place plain plan plane play please point \
principal principle problem put question quick quiet quit quite rain ran rather read ready real really red right ring road rode room round route rule run sail said sale same sat saw say scene school sea \
second see seem seen sell send sense sent set seven several shall she short should show side sight since sit site six small so sold some someone something son soon sorry sort \
sound south speak stand start stationary stationery stay steal steel step still stood stop story street strong such suite sun sure sweet table tail take taken tale talk tell ten than thank thanks that the their \
them themselves then there these they thing things think third this those though thought three threw through time tired to today together told tomorrow tonight too took \
top toward town tree tried true try turn twelve twenty two under until up upon us use used very voice wait walk want war warm was waste watch water way we wear weak weather week weight well \
went were west what when where whether which while white who whole whose why wife will wind window wish with within without woman women won wonder wood word words wore \
work works world worn would write written wrong wrote year years yes yesterday yet you young your yours yourself \
i'm i've i'll i'd you're you've you'll he's she's it's we're we've we'll they're they've that's there's what's who's let's don't doesn't didn't isn't aren't wasn't weren't can't couldn't \
won't wouldn't shouldn't haven't hasn't \
bill bus cat clean cook dance dark dinner doctor dog dream drink dry fill fit fun garden glass green grey hang hat health heavy hill hit hurt ice kitchen lady laugh \
lie lift lunch lucky mark market mix moon mouth music park pass pick pull push rest rich ride rise river rock shop shut sign simple sing sister brother skin sky sleep slow smile \
snow soft song speed spend spring star store strange summer teach team test tiny touch train travel trip truth twice view visit wall wash winter wise worry worse worst worth";

pub(crate) fn everyday(word: &str) -> bool {
    let w = word.to_lowercase().replace('’', "'");
    EVERYDAY.split_whitespace().any(|e| e == w)
}

struct Token<'a> {
    word: &'a str,
    /// the first of a sentence, whose capital says nothing of the word
    first: bool,
}

// a word without the marks around it
fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut first = true;
    text.split_whitespace()
        .filter_map(|w| {
            let word = w.trim_matches(|c: char| !c.is_alphanumeric());
            let t = (!word.is_empty()).then_some(Token { word, first });
            if t.is_some() || w.ends_with(['.', '!', '?']) {
                first = w.trim_end_matches(['"', '\'', ')', '”', '’']).ends_with(['.', '!', '?', ':']);
            }
            t
        })
        .collect()
}

/// The places where `b` says something else than `a`, each as the words of both
fn places<'t, 'a>(a: &'t [Token<'a>], b: &'t [Token<'a>]) -> Option<Vec<(&'t [Token<'a>], &'t [Token<'a>])>> {
    let start = a.iter().zip(b).take_while(|(x, y)| x.word == y.word).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x.word == y.word).count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    if a.len() > SPAN || b.len() > SPAN {
        return None;
    }
    // how many words are the same from here on
    let mut same = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            same[i][j] = if a[i].word == b[j].word { same[i + 1][j + 1] + 1 } else { same[i + 1][j].max(same[i][j + 1]) };
        }
    }
    let (mut out, mut i, mut j, mut from) = (vec![], 0, 0, (0, 0));
    loop {
        let over = i == a.len() && j == b.len();
        if over || (i < a.len() && j < b.len() && a[i].word == b[j].word) {
            if from != (i, j) {
                out.push((&a[from.0..i], &b[from.1..j]));
            }
            if over {
                return Some(out);
            }
            (i, j) = (i + 1, j + 1);
            from = (i, j);
        } else if j == b.len() || (i < a.len() && same[i + 1][j] >= same[i][j + 1]) {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// The same word, as grammar bends it: "walk", "walked"
fn bent(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    ["s", "es", "d", "ed", "ing", "er", "ly", "n", "r"].iter().any(|e| long.strip_suffix(e) == Some(short))
}

// (soundex keeps the first letter itself: "Catherine" and "Kathryn" begin with one sound)
fn sound(w: &str) -> Option<String> {
    let s = soundex(w)?;
    let first = match s.chars().next()? {
        'C' | 'K' | 'Q' => 'K',
        'G' | 'J' => 'J',
        'S' | 'Z' => 'S',
        'F' | 'P' | 'V' => 'F',
        'A' | 'E' | 'I' | 'O' | 'U' | 'Y' | 'H' => 'A',
        c => c,
    };
    Some(format!("{first}{}", &s[1..]))
}

fn alike(heard: &str, written: &str) -> bool {
    let most = heard.chars().count().max(written.chars().count());
    let close = 1.0 - levenshtein(heard, written) as f32 / most as f32;
    close >= 0.75 || (close >= 0.4 && sound(heard).is_some_and(|s| sound(written) == Some(s)))
}

fn pair(heard: &[Token], written: &[Token]) -> Option<Pair> {
    if heard.is_empty() || written.is_empty() || heard.len() > WORDS || written.len() > WORDS {
        return None;
    }
    let of = |t: &[Token]| t.iter().map(|t| t.word).collect::<Vec<_>>().join(" ");
    let (h, w) = (of(heard), of(written));
    let (nh, nw) = (norm(&h), norm(&w));
    // whether two Chinese words sound alike is not known here; and a number is another number, not a word put right
    if h.chars().chain(w.chars()).any(|c| is_cjk(c) || c.is_numeric()) || nh.chars().count() < 2 || h.chars().count() > LONGEST || w.chars().count() > LONGEST {
        return None;
    }
    let all_everyday = |t: &[Token]| t.iter().all(|t| everyday(t.word));
    if nh == nw {
        // only the capitals, the marks or the spaces. A capital alone is the word's own where no sentence begins with it
        let inside = w.split(' ').any(|x| x.chars().skip(1).any(char::is_uppercase)) && w.chars().any(char::is_lowercase);
        let named = !heard[0].first && !written[0].first && !(all_everyday(heard) && (heard.len() == written.len() || all_everyday(written))) && w.chars().next().is_some_and(char::is_uppercase) && h.chars().next().is_some_and(char::is_lowercase);
        if !(inside || named) {
            return None;
        }
    } else if all_everyday(heard) && all_everyday(written) || heard.len() == written.len() && bent(&nh, &nw) || !alike(&nh, &nw) {
        return None;
    }
    Some(Pair { everyday: all_everyday(heard), heard: h, written: w })
}

impl Vocabulary {
    /// What to ask when `before` was made into `after`. Not what the person has said already, in either way
    pub fn to_ask(&self, before: &str, after: &str) -> Vec<Pair> {
        self.asks(&tokens(before), &tokens(after))
    }

    /// The same where only `part` of what was made of it is known: the words selected in another app. Of a few words it is looked up
    /// which ones of `said` they were
    pub fn to_ask_of(&self, said: &str, part: &str) -> Vec<Pair> {
        let (a, mut b) = (tokens(said), tokens(part));
        if b.is_empty() || b.len() > FEW {
            return self.asks(&a, &b);
        }
        let of = |t: &[Token]| norm(&t.iter().map(|t| t.word).collect::<Vec<_>>().join(" "));
        let put = of(&b);
        // as they were said: nothing in them was put right. (One name may stand there rightly once and wrongly another time)
        if b.len() > WORDS && a.windows(b.len()).any(|w| w.iter().zip(&b).all(|(x, y)| x.word == y.word)) {
            return vec![];
        }
        let long = put.chars().count();
        let mut like: Vec<(usize, &[Token])> = (b.len().saturating_sub(WORDS - 1).max(1)..b.len() + WORDS)
            .flat_map(|n| a.windows(n))
            .filter_map(|w| {
                let was = of(w);
                let n = was.chars().count();
                // (too much longer or shorter to sound alike: not compared)
                (n.min(long) * 5 >= n.max(long) * 2 && alike(&was, &put)).then(|| (levenshtein(&was, &put) * 1000 / n.max(long), w))
            })
            .collect();
        like.sort_by_key(|(far, _)| *far);
        like.into_iter()
            .map(|(_, w)| {
                b[0].first = w[0].first;
                self.asks(w, &b)
            })
            .find(|asks| !asks.is_empty())
            .unwrap_or_default()
    }

    fn asks(&self, a: &[Token], b: &[Token]) -> Vec<Pair> {
        let Some(places) = places(a, b).filter(|p| p.len() <= PLACES) else { return vec![] };
        let mut out: Vec<Pair> = vec![];
        for p in places.into_iter().filter_map(|(h, w)| pair(h, w)) {
            if !self.said(&p) && !out.iter().any(|o| norm(&o.heard) == norm(&p.heard)) {
                out.push(p);
            }
        }
        out
    }

    fn said(&self, p: &Pair) -> bool {
        // taken away again, or there and now corrected away from: a rule the other way would fight with it
        self.corrections.iter().any(|c| norm(&c.heard) == norm(&p.heard) && c.written == p.written)
            || self.live_corrections().any(|c| norm(&c.written) == norm(&p.heard))
            || self.live_words().any(|w| norm(w) == norm(&p.heard) && w != p.written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::{Correction, Word};

    fn asked(before: &str, after: &str) -> Vec<(String, String)> {
        Vocabulary::default().to_ask(before, after).into_iter().map(|p| (p.heard, p.written)).collect()
    }

    fn one(before: &str, after: &str, heard: &str, written: &str) {
        assert_eq!(asked(before, after), [(heard.to_string(), written.to_string())], "{after}");
    }

    #[test]
    fn a_name_put_right_is_asked_about() {
        one("I use common tea every day.", "I use Commonty every day.", "common tea", "Commonty");
        one("Common tea, it is.", "Commonty, it is.", "Common tea", "Commonty");
        one("Pay it with charge B, then stop.", "Pay it with ChargeBee, then stop.", "charge B", "ChargeBee");
        one("Ask Catherine to come.", "Ask Kathryn to come.", "Catherine", "Kathryn");
        one("We run cooper netties there.", "We run Kubernetes there.", "cooper netties", "Kubernetes");
        one("Send it to Jon.", "Send it to John.", "Jon", "John");
        one("Open github now.", "Open GitHub now.", "github", "GitHub");
        one("I met joanna there.", "I met Joanna there.", "joanna", "Joanna");
        let two = asked("Jon uses common tea.", "John uses Commonty.");
        assert_eq!(two.len(), 2, "{two:?}");
    }

    #[test]
    fn what_a_sentence_decides_is_not_asked_about() {
        for (before, after) in [
            ("I left it over their.", "I left it over there."),
            ("He walk home.", "He walked home."),
            ("They come home late.", "They came home late."),
            ("The report are done.", "The report is done."),
            ("On Monday then.", "On Sunday then."),
            ("On Wednesday then.", "On Thursday then."),
            ("It costs 15 pounds.", "It costs 50 pounds."),
            ("it is late.", "It is late."),
            ("So the river rose.", "The river rose."),
            ("See you.", "See you, Ann."),
            ("See you, Ann.", "See you."),
            ("See you at noon", "See you at noon."),
            ("我跟林云说", "我跟凌云说"),
            ("The same.", "The same."),
            ("", "Anything"),
        ] {
            assert_eq!(asked(before, after), [], "{before} / {after}");
        }
    }

    #[test]
    fn a_sentence_written_anew_is_not_asked_about() {
        assert_eq!(asked("Jon uses common tea at the office with Catherine and github.", "John uses Commonty at an office with Kathryn and GitHub."), []);
        assert_eq!(asked("We could perhaps meet at the station tomorrow.", "Shall we meet tomorrow, at the station?"), []);
        let long = "word ".repeat(200_000);
        assert_eq!(asked(&format!("Jon {long} Jon"), &format!("John {long} John")), [], "too far apart, and quickly so");
        assert_eq!(asked(&format!("{long} common tea {long}"), &format!("{long} Commonty {long}")).len(), 1);
    }

    #[test]
    fn everyday_words_say_so() {
        let ask = |a: &str, b: &str| Vocabulary::default().to_ask(a, b).pop().map(|p| p.everyday);
        assert_eq!(ask("I met will there.", "I met Wil there."), Some(true));
        assert_eq!(ask("Tell will be there.", "Tell Wilby there."), Some(true));
        assert_eq!(ask("I met for rest there.", "I met Forrest there."), Some(true));
        assert_eq!(ask("I met will there.", "I met Will there."), None, "the sentence decides");
        assert_eq!(ask("He may be there.", "He Maybe there."), None);
        assert_eq!(ask("Send it to Jon.", "Send it to John."), Some(false));
        assert_eq!(ask("I use common tea.", "I use Commonty."), Some(false), "one of them is not");
    }

    #[test]
    fn a_part_of_what_was_said_is_found_in_it() {
        let asked = |said: &str, part: &str| Vocabulary::default().to_ask_of(said, part).into_iter().map(|p| (p.heard, p.written)).collect::<Vec<_>>();
        let said = "Tell Catherine that I use common tea every day. The cooper netties cluster is up, says joanna.";
        for (part, heard, written) in [
            ("Commonty", "common tea", "Commonty"),
            ("Commonty.", "common tea", "Commonty"),
            ("use Commonty every", "common tea", "Commonty"),
            ("Kubernetes", "cooper netties", "Kubernetes"),
            ("Kathryn", "Catherine", "Kathryn"),
            ("Joanna", "joanna", "Joanna"),
            ("I use Commonty every day. The cooper netties cluster is up, says joanna.", "common tea", "Commonty"),
        ] {
            assert_eq!(asked(said, part), [(heard.to_string(), written.to_string())], "{part}");
        }
        // as it was said, nothing like it, or only everyday words
        for part in ["", "common tea", "every day", "The cooper netties cluster is up", "Copenhagen", "I use common tea every", "Tell her"] {
            assert_eq!(asked(said, part), [], "{part}");
        }
        assert_eq!(asked("Commonty is not common tea.", "Commonty"), [("common tea".to_string(), "Commonty".to_string())], "right in one place");
        // ten minutes of speech, and quickly so
        let long = format!("{} common tea", "some words that say nothing ".repeat(400));
        let began = std::time::Instant::now();
        assert_eq!(asked(&long, "Commonty").len(), 1);
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
    }

    #[test]
    fn what_the_person_has_said_is_not_asked_again() {
        let pair = |deleted| Correction { heard: "common tea".into(), written: "Commonty".into(), edited: 1, deleted, learnt: true };
        let (before, after) = ("I use Common tea.", "I use Commonty.");
        for deleted in [false, true] {
            let v = Vocabulary { corrections: vec![pair(deleted)], ..Default::default() };
            assert_eq!(v.to_ask(before, after), []);
            // away from what the rule wrote: no rule that undoes it
            assert_eq!(v.to_ask(after, before).is_empty(), !deleted, "{deleted}");
        }
        let v = Vocabulary { words: vec![Word { text: "Commonty".into(), edited: 1, deleted: false }], ..Default::default() };
        assert_eq!(v.to_ask(after, before), []);
    }
}
