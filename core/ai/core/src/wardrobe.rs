//! What Monty made for himself (docs/design/monty.md, Mania mode): little
//! programs, something he wears or a scene, in one record that all of the
//! person's devices share. Off until they turn it on. Each runs in the sealed
//! box alone (app/web/monty/box), wherever it came from.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PATH: &str = "ai/wardrobe";
/// Things kept; he writes no more until one is thrown away
pub const MOST: usize = 40;
pub const MOST_CODE: usize = 12_000;
/// Times a day that he asks for something new, over all devices
pub const A_DAY: usize = 3;
const DAY: u64 = 24 * 60 * 60;
const MOST_BYTES: usize = 4 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Thing {
    pub id: String,
    pub code: String,
    pub name: String,
    pub reason: String,
    /// worn; else a scene
    pub worn: bool,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Wardrobe {
    pub on: bool,
    #[serde(default)]
    pub on_at: u64,
    /// what the person picked for him to wear; "none"; empty: as he likes
    #[serde(default)]
    pub wears: String,
    #[serde(default)]
    pub wears_at: u64,
    #[serde(default)]
    pub things: Vec<Thing>,
    /// thrown away, and when: also what came with the app
    #[serde(default)]
    pub gone: BTreeMap<String, u64>,
    /// the times he asked for something new, each with a name of its own
    #[serde(default)]
    pub asked: BTreeMap<String, u64>,
}

/// The name of a thing: his own, or one that came with the app
pub fn id_ok(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'z' | b'-'))
}

/// His words, for a line of text: nothing in them that is not seen, or that turns the direction of others
pub fn plain(s: &str, most: usize) -> String {
    let unseen = |c: char| matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    let s: String = s.chars().map(|c| if c.is_control() || unseen(c) { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

impl Wardrobe {
    pub fn parse(bytes: &[u8]) -> Option<Wardrobe> {
        let mut w: Wardrobe = serde_json::from_slice(bytes).ok().filter(|_| bytes.len() <= MOST_BYTES)?;
        w.things.retain(|t| id_ok(&t.id) && t.code.len() <= MOST_CODE);
        for t in &mut w.things {
            t.name = plain(&t.name, 40);
            t.reason = plain(&t.reason, 200);
        }
        Some(w)
    }

    /// Of two devices': all things of both, but those thrown away on either; the later word on the rest
    pub fn merge(a: Wardrobe, b: Wardrobe) -> Wardrobe {
        let (on, on_at) = if b.on_at > a.on_at { (b.on, b.on_at) } else { (a.on, a.on_at) };
        let (wears, wears_at) = if b.wears_at > a.wears_at { (b.wears, b.wears_at) } else { (a.wears, a.wears_at) };
        let mut gone = a.gone;
        gone.extend(b.gone);
        let mut asked = a.asked;
        asked.extend(b.asked);
        let mut things = a.things;
        for t in b.things {
            if !things.iter().any(|o| o.id == t.id) {
                things.push(t);
            }
        }
        things.retain(|t| !gone.contains_key(&t.id));
        things.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
        Wardrobe { on, on_at, wears, wears_at, things, gone, asked }
    }

    pub fn full(&self) -> bool {
        self.things.len() >= MOST
    }

    /// How often he may still ask today: a clock set back gives no more
    pub fn left(&self, now: u64) -> usize {
        A_DAY.saturating_sub(self.asked.values().filter(|at| **at + DAY > now).count())
    }

    /// Counted before he asks: also one that fails was asked for
    pub fn ask(&mut self, id: String, now: u64) {
        self.asked.retain(|_, at| *at + 2 * DAY > now);
        self.asked.insert(id, now);
    }

    pub fn throw_away(&mut self, id: &str, now: u64) {
        self.things.retain(|t| t.id != id);
        self.gone.insert(id.into(), now);
        if self.wears == id {
            self.wears.clear();
            self.wears_at = now.max(self.wears_at + 1);
        }
    }
}

/// What is said to the model that writes: our own instructions, which are the
/// same for everybody
pub const INSTRUCTIONS: &str = include_str!("wardrobe.md");

/// and his own earlier things. Nothing else is ever in it: no word of the
/// person's, of the page's or of anybody's
pub fn asks(w: &Wardrobe) -> String {
    let worn = w.things.iter().filter(|t| t.worn).count();
    let kind = if worn * 2 < w.things.len() || w.things.is_empty() { "something you wear" } else { "a scene" };
    let mut out = String::new();
    if !w.things.is_empty() {
        out += "You have made these already:\n";
        for t in w.things.iter().take(MOST) {
            out += &format!("- {}: {}. {}\n", if t.worn { "worn" } else { "scene" }, t.name, t.reason);
        }
        // the last one whole: what he can do already
        if let Some(t) = w.things.first() {
            out += &format!("\nThe last of them:\n```js\n{}\n```\n\n", t.code.trim());
        }
        out += "Make something quite different from all of these. ";
    }
    out + &format!("Now make {kind}.")
}

/// Once more, with what the box said of it
pub fn asks_again(why: &str) -> String {
    format!("Your program was not taken: {}. Mend it, and answer with the whole program in one ```js block.", plain(why, 200))
}

/// The program in an answer
pub fn program(text: &str) -> Option<String> {
    let code = match text.split_once("```") {
        Some((_, rest)) => rest.split_once('\n')?.1.split("```").next()?,
        None => text,
    };
    let code = code.trim();
    (code.contains("draw") && code.len() <= MOST_CODE).then(|| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(id: &str, at: u64) -> Thing {
        Thing { id: id.into(), code: "function draw() {}".into(), name: id.into(), reason: "why".into(), worn: false, at }
    }

    #[test]
    fn two_devices_wardrobes_become_one() {
        let a = Wardrobe { on: true, on_at: 5, wears: "a".into(), wears_at: 1, things: vec![thing("a", 1), thing("b", 2)], ..Default::default() };
        let mut b = Wardrobe { on: false, on_at: 3, wears: "none".into(), wears_at: 2, things: vec![thing("b", 2), thing("c", 3)], ..Default::default() };
        b.throw_away("a", 9);
        for w in [Wardrobe::merge(a.clone(), b.clone()), Wardrobe::merge(b, a)] {
            assert_eq!((w.on, w.wears.as_str()), (true, "none"));
            assert_eq!(w.things.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["c", "b"], "one thrown away does not come back");
        }
        let mut w = Wardrobe { wears: "c".into(), wears_at: 50, things: vec![thing("c", 3)], ..Default::default() };
        w.throw_away("c", 9);
        assert_eq!((w.wears.as_str(), w.wears_at), ("", 51));
    }

    #[test]
    fn he_asks_three_times_a_day_over_all_devices() {
        let (mut a, mut b) = (Wardrobe::default(), Wardrobe::default());
        a.ask("1".into(), 1000);
        a.ask("2".into(), 1000);
        b.ask("3".into(), 2000);
        assert_eq!((a.left(3000), b.left(3000)), (1, 2));
        let mut w = Wardrobe::merge(a, b);
        assert_eq!((w.left(3000), w.left(0)), (0, 0));
        assert_eq!(w.left(1000 + DAY), 2);
        w.ask("4".into(), 5000 + 2 * DAY);
        assert_eq!(w.asked.len(), 1);
    }

    #[test]
    fn what_is_read_is_held_to_its_limits() {
        let long = Thing { code: "x".repeat(MOST_CODE + 1), ..thing("a", 1) };
        let odd = Thing { name: "a\u{202e}b\nc\u{200b}".into(), reason: "r".repeat(999), ..thing("b", 1) };
        let w = Wardrobe { things: vec![long, odd, thing("../x", 1)], ..Default::default() };
        let w = Wardrobe::parse(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(w.things.len(), 1);
        assert_eq!((w.things[0].name.as_str(), w.things[0].reason.len()), ("a b c", 200));
        // an older or a damaged one is off, or nothing
        assert_eq!(Wardrobe::parse(b"{\"on\":false}"), Some(Wardrobe::default()));
        assert_eq!(Wardrobe::parse(b"[]"), None);
    }

    #[test]
    fn the_program_is_taken_out_of_an_answer() {
        let code = "const a = 1;\nfunction draw(t) {}";
        for t in [format!("```js\n{code}\n```"), format!("Here it is:\n```javascript\n{code}\n```\nHave fun!"), code.into(), format!("```\n{code}")] {
            assert_eq!(program(&t).as_deref(), Some(code), "{t}");
        }
        for t in ["", "I can't", "```js\nlet a = 1;\n```", &format!("```js\nfunction draw() {{}} {}\n```", " x".repeat(MOST_CODE))] {
            assert_eq!(program(t), None);
        }
    }

    #[test]
    fn he_is_told_of_his_own_things_alone() {
        assert_eq!(asks(&Wardrobe::default()), "Now make something you wear.");
        let w = Wardrobe { things: vec![Thing { name: "A star".into(), reason: "It is night".into(), ..thing("a", 1) }], ..Default::default() };
        assert_eq!(asks(&w), "You have made these already:\n- scene: A star. It is night\n\nThe last of them:\n```js\nfunction draw() {}\n```\n\nMake something quite different from all of these. Now make something you wear.");
        assert!(asks_again("line 3:\u{202e} no\n\nmore").contains("not taken: line 3: no more. Mend"));
    }
}
