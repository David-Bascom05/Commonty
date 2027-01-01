//! Scripted words in place of the models. Everything between is the real
//! engine: the lines, what is solid and what may still change, `stop`, and
//! each way to fail. Words come by how much sound is fed, whatever is in it:
//! real sound at the pace of speech looks as the real thing does.

use crate::audio::RATE;
use crate::engine::{Models, Translator};
use crate::listen::Recogniser;
use crate::tongues::Tongue;
use crate::{text, Engine, Error, Lang};
use std::time::{Duration, Instant};

/// Which of the things that can happen, happens. The default: all is well.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// `load` answers this
    pub refuse: Option<Error>,
    /// the translator gives up after so many translations
    pub break_after: Option<usize>,
    /// each translation takes this long; over a second it falls behind
    pub slow: Duration,
    /// it says "right" for "left"
    pub wrong: bool,
}

/// Said over and over, by two people in turn: the words, their translation
pub const SCRIPT: [(&str, &str); 5] = [
    (
        "你好，请问附近有没有地铁站？",
        "Hello, is there a subway station nearby?",
    ),
    (
        "Yes, go straight and turn left at the bank.",
        "有，直走，到银行左转。",
    ),
    (
        "大概要走多长时间？我的火车是下午三点的。",
        "About how long is the walk? My train is at three in the afternoon.",
    ),
    ("Ten minutes, you have enough time.", "十分钟，你的时间够。"),
    ("太好了，谢谢你！", "Great, thank you!"),
];

/// Written text in the languages a talk does not have
pub const WRITTEN: [(&str, &str, &str); 7] = [
    ("zh", "12 Garden Road", "花园路12号"),
    ("en", "花园路12号", "12 Garden Road"),
    ("es", "Where is the station?", "¿Dónde está la estación?"),
    ("en", "¿Dónde está la estación?", "Where is the station?"),
    // a mistake the real model made
    ("es", "Peanuts too.", "Las manzanas también."),
    ("en", "Las manzanas también.", "The apples too."),
    ("es", "The train leaves on Thursday at ten to eight.", "El tren sale el lunes a las 8:10."),
];

impl Engine {
    /// `load` with scripted words; no files are read
    pub fn stand_in(plan: Plan) -> Result<Engine, Error> {
        match plan.refuse {
            Some(error) => Err(error),
            None => Ok(Engine::of(Models {
                recogniser: Box::new(Script::default()),
                translator: Box::new(Phrasebook {
                    made: 0,
                    break_after: plan.break_after,
                    slow: plan.slow,
                    wrong: plan.wrong,
                }),
            })),
        }
    }
}

/// What a recogniser writes at once: 480 ms of sound, two words of it
const BLOCK: usize = RATE * 480 / 1000;
/// Blocks of nothing between two people
const BREAK: usize = 4;

#[derive(Default)]
pub(crate) struct Script {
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
            for (said, _) in SCRIPT.iter().cycle() {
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
    wrong: bool,
}

impl Translator for Phrasebook {
    fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, last: bool, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        if self.break_after.is_some_and(|n| self.made >= n) {
            return Err(Error::Broke { detail: "as planned".into() });
        }
        self.made += 1;
        // as a model does: a word at a time, and no further where it is not wanted
        let begun = Instant::now();
        while begun.elapsed() < self.slow {
            if !made(committed) {
                return Err(Error::Broke { detail: "stopped".into() });
            }
            std::thread::sleep(self.slow.min(Duration::from_millis(10)));
        }
        let Some((said, translation)) = SCRIPT.iter().find(|(said, _)| said.starts_with(source))
        else {
            return Ok(committed.to_string());
        };
        let units = text::units(translation);
        let upto = if last { units.len() } else { units.len() * source.len() / said.len() };
        // the newest word is often another one until more is heard
        let mut out = units[..upto].concat();
        if self.wrong {
            out = out.replace('左', "右");
        }
        if !last && upto < units.len() {
            out += if to == Lang::En { " well" } else { "吧" };
        }
        let out = if out.starts_with(committed) { out } else { committed.to_string() };
        made(&out);
        Ok(out)
    }

    fn write(&mut self, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        match WRITTEN.iter().find(|(code, said, _)| *code == to.code && *said == source) {
            Some((_, _, translation)) => {
                if !made(translation) {
                    return Err(Error::Broke { detail: "stopped".into() });
                }
                Ok((*translation).into())
            }
            None => self.translate(text::detect(source), text::detect(to.name), source, "", true, made),
        }
    }
}
