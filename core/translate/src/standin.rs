//! Scripted words in place of the models. Everything between is the real
//! engine: the lines, what is solid and what may still change, `stop`, and
//! each way to fail. Words come by how much sound is fed, whatever is in it:
//! real sound at the pace of speech looks as the real thing does.

use crate::audio::RATE;
use crate::engine::{Models, Translator};
use crate::listen::{Recogniser, Voices};
use crate::{text, Engine, Error, Lang, Options};
use std::time::Duration;

/// Which of the things that can happen, happens. The default: all is well.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// `load` answers this
    pub refuse: Option<Error>,
    /// the translator gives up after so many translations
    pub break_after: Option<usize>,
    /// each translation takes this long; over a second it falls behind
    pub slow: Duration,
}

/// Said over and over: the speaker, the words, their translation
pub const SCRIPT: [(u32, &str, &str); 5] = [
    (0, "你好，请问附近有没有地铁站？", "Hello, is there a subway station nearby?"),
    (1, "Yes, go straight and turn left at the bank.", "有，直走，到银行左转。"),
    (0, "大概要走多长时间？我的火车是下午三点的。", "About how long is the walk? My train is at three in the afternoon."),
    (1, "Ten minutes, you have enough time.", "十分钟，你的时间够。"),
    (0, "太好了，谢谢你！", "Great, thank you!"),
];

impl Engine {
    /// `load` with scripted words; no files are read
    pub fn stand_in(options: Options, plan: Plan) -> Result<Engine, Error> {
        match plan.refuse {
            Some(error) => Err(error),
            None => Ok(Engine::of(Models {
                recogniser: Box::new(Script::default()),
                translator: Box::new(Phrasebook { made: 0, break_after: plan.break_after, slow: plan.slow }),
                voices: options.speakers.then(|| Box::new(Turns(0)) as Box<dyn Voices>),
            })),
        }
    }
}

/// What a recogniser writes at once: 480 ms of sound, two words of it
const BLOCK: usize = RATE * 480 / 1000;
/// Blocks of nothing between two people
const BREAK: usize = 4;

#[derive(Default)]
struct Script {
    samples: usize,
    blocks: usize,
}

impl Recogniser for Script {
    fn hear(&mut self, pcm: &[i16]) -> Result<String, Error> {
        self.samples += pcm.len();
        let mut new = String::new();
        while self.samples >= BLOCK {
            self.samples -= BLOCK;
            let mut at = self.blocks;
            self.blocks += 1;
            for (_, said, _) in SCRIPT.iter().cycle() {
                let words = text::units(said);
                let blocks = words.len().div_ceil(2);
                if at < blocks {
                    new += &words[at * 2..(at * 2 + 2).min(words.len())].concat();
                    break;
                }
                if at < blocks + BREAK {
                    break;
                }
                at -= blocks + BREAK;
            }
        }
        Ok(new)
    }

    fn pause(&self) -> bool {
        true
    }

    fn finish(&mut self) -> Result<String, Error> {
        *self = Script::default();
        Ok(String::new())
    }
}

struct Phrasebook {
    made: usize,
    break_after: Option<usize>,
    slow: Duration,
}

impl Translator for Phrasebook {
    fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<String, Error> {
        if self.break_after.is_some_and(|n| self.made >= n) {
            return Err(Error::Broke { detail: "as planned".into() });
        }
        self.made += 1;
        std::thread::sleep(self.slow);
        let Some((_, said, translation)) = SCRIPT.iter().find(|(_, said, _)| said.starts_with(source)) else { return Ok(committed.to_string()) };
        let units = text::units(translation);
        let upto = if last { units.len() } else { units.len() * source.len() / said.len() };
        // the newest word is often another one until more is heard
        let mut out = units[..upto].concat();
        if !last && upto < units.len() {
            out += if to == Lang::En { " well" } else { "吧" };
        }
        Ok(if out.starts_with(committed) { out } else { committed.to_string() })
    }
}

struct Turns(usize);
impl Voices for Turns {
    fn hear(&mut self, _: &[i16]) {}
    fn line(&mut self) -> Option<u32> {
        self.0 += 1;
        Some(SCRIPT[(self.0 - 1) % SCRIPT.len()].0)
    }
}
