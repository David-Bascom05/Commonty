//! Sound samples of the translator's voice (docs/design/translator-voice-live.md).
//! Words reach the engine's events as fast as they would be translated, and
//! what a listener would hear is written down, silences included, on a clock
//! on which computing takes no time.
//!
//!   cargo run --release --example speak_live -- OUT_DIR speak MODEL MMPROJ
//!
//! Each sentence is written twice: `words`, one running utterance fed as the
//! words come, and `pieces`, each piece an utterance of its own once it is
//! whole, as the phone's voice is used (the same model stands in for it).

use commonty_translate::voice::{Mouth, Sound, State, Voice};
use commonty_translate::{Error, Event, Lang};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const RATE: usize = 24_000;
const FRAME: usize = 1920; // 80 ms
/// the translator's step
const STEP_MS: usize = 480;

/// `native/voice/speak.cpp`
struct Program {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    open: bool,
}

fn broke(e: impl std::fmt::Display) -> Error {
    Error::Broke { detail: e.to_string() }
}

impl Program {
    fn start(command: &[String]) -> Result<Self, Error> {
        let mut child = Command::new(&command[0]).args(&command[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(broke)?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(broke("no pipes"));
        };
        let mut program = Program { child, to, from: BufReader::new(from), open: false };
        program.answer()?;
        Ok(program)
    }

    fn answer(&mut self) -> Result<serde_json::Value, Error> {
        let mut line = String::new();
        self.from.read_line(&mut line).map_err(broke)?;
        let answer: serde_json::Value = serde_json::from_str(&line).map_err(broke)?;
        match answer.get("error") {
            Some(e) => Err(broke(e)),
            None => Ok(answer),
        }
    }

    fn ask(&mut self, request: &serde_json::Value) -> Result<serde_json::Value, Error> {
        writeln!(self.to, "{request}").map_err(broke)?;
        self.answer()
    }
}

impl Voice for Program {
    fn say(&mut self, lang: Lang, words: &str, last: bool) -> Result<(), Error> {
        let mut request = serde_json::json!({ "text": words, "last": last });
        if !self.open {
            request["lang"] = serde_json::json!(lang);
        }
        self.ask(&request)?;
        self.open = true;
        Ok(())
    }

    fn pull(&mut self, most: usize) -> Result<Sound, Error> {
        loop {
            let answer = self.ask(&serde_json::json!({ "pull": (most / FRAME).max(1) }))?;
            let mut bytes = vec![0; 2 * answer["samples"].as_u64().unwrap_or(0) as usize];
            self.from.read_exact(&mut bytes).map_err(broke)?;
            let state = match answer["state"].as_str() {
                Some("over") => State::Over,
                Some("waiting") => State::Waiting,
                _ => State::Speaking,
            };
            // the silence a voice begins with is left out, and takes no time
            if bytes.is_empty() && state == State::Speaking {
                continue;
            }
            self.open &= state != State::Over;
            let pcm = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            return Ok(Sound { pcm, state });
        }
    }

    /// The next `say` names its language, which begins anew
    fn stop(&mut self) {
        self.open = false;
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Sample {
    name: &'static str,
    lang: Lang,
    text: &'static str,
    /// before this piece the translator is this late
    late: Option<(usize, usize)>,
}

const SAMPLES: [Sample; 3] = [
    Sample { name: "1-english", lang: Lang::En, late: None, text: "The U.N. also hopes to finalize a fund to help countries affected by global warming to cope with the impacts." },
    Sample { name: "2-mandarin", lang: Lang::Zh, late: None, text: "联合国还希望最终成立一项基金，帮助有关国家应对全球变暖的影响。" },
    Sample { name: "3-english-late-word", lang: Lang::En, late: Some((7, 4000)), text: "Soon, officers equipped with riot gear entered the yard and cornered the inmates with tear gas." },
];

/// The pieces the translator would give: one and two English words in turn,
/// or two Chinese characters
fn steps(s: &Sample) -> Vec<String> {
    match s.lang {
        Lang::En => {
            let words: Vec<&str> = s.text.split(' ').collect();
            let (mut out, mut at, mut n) = (Vec::new(), 0, 1);
            while at < words.len() {
                let space = if at == 0 { "" } else { " " };
                out.push(format!("{space}{}", words[at..(at + n).min(words.len())].join(" ")));
                at += n;
                n = 3 - n;
            }
            out
        }
        Lang::Zh => s.text.chars().collect::<Vec<_>>().chunks(2).map(|c| c.iter().collect()).collect(),
    }
}

/// When each event comes, in ms
fn events(s: &Sample, pieces: bool) -> Vec<(usize, Event)> {
    let steps = steps(s);
    let (mut out, mut solid, mut line, mut at) = (Vec::new(), String::new(), 0, 0);
    for (i, step) in steps.iter().enumerate() {
        if let Some((before, ms)) = s.late {
            if i == before {
                at += ms;
            }
        }
        solid.push_str(step);
        let last = i + 1 == steps.len();
        // the phone's voice is given a piece up to a mark, or from 4 words
        // (7 characters) on
        let whole = last
            || pieces
                && (solid.ends_with([',', '.', '，', '。'])
                    || match s.lang {
                        Lang::En => solid.split_whitespace().count() >= 4,
                        Lang::Zh => solid.chars().count() >= 7,
                    });
        if !pieces || whole {
            out.push((at, Event::Translated { line, lang: s.lang, solid: solid.clone(), open: String::new() }));
        }
        if whole {
            out.push((at, Event::Done { line }));
            line += 1;
            solid.clear();
        }
        at += STEP_MS;
    }
    out
}

fn heard(mouth: &mut Mouth<Program>, events: &[(usize, Event)]) -> Result<Vec<i16>, Error> {
    let (mut pcm, mut next) = (Vec::new(), 0);
    while next < events.len() || !mouth.is_quiet() {
        while next < events.len() && events[next].0 * RATE / 1000 <= pcm.len() {
            mouth.hear(&events[next].1);
            next += 1;
        }
        let sound = mouth.pull(FRAME)?;
        if sound.is_empty() {
            pcm.extend([0; FRAME]);
        } else {
            pcm.extend(sound);
        }
        if pcm.len() > 120 * RATE {
            return Err(broke("the sample does not end"));
        }
    }
    Ok(pcm)
}

fn wav(path: &std::path::Path, pcm: &[i16]) -> std::io::Result<()> {
    let data = 2 * pcm.len() as u32;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]); // PCM, one channel
    out.extend((RATE as u32).to_le_bytes());
    out.extend((2 * RATE as u32).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    out.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, command @ ..] = args.as_slice() else {
        return Err("usage: speak_live OUT_DIR speak MODEL MMPROJ".into());
    };
    if command.is_empty() {
        return Err("usage: speak_live OUT_DIR speak MODEL MMPROJ".into());
    }
    std::fs::create_dir_all(out)?;
    let mut mouth = Mouth::new(Program::start(command)?);
    for sample in &SAMPLES {
        for (way, pieces) in [("words", false), ("pieces", true)] {
            let events = events(sample, pieces);
            let pcm = heard(&mut mouth, &events)?;
            let loud: Vec<usize> = (0..pcm.len() / 480).filter(|i| pcm[i * 480..(i + 1) * 480].iter().any(|s| s.unsigned_abs() > 600)).collect();
            let gap = loud.windows(2).map(|w| (w[1] - w[0] - 1) * 20).max().unwrap_or(0);
            let last_word = events.last().map_or(0, |e| e.0);
            let file = format!("{}-{way}.wav", sample.name);
            println!("{file}: first sound at {} ms, the last word comes at {last_word} ms, sound ends at {} ms, longest silence inside {gap} ms", loud.first().map_or(0, |i| i * 20), pcm.len() * 1000 / RATE);
            wav(&std::path::Path::new(out).join(file), &pcm)?;
        }
    }
    Ok(())
}
