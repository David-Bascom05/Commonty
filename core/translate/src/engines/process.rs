//! Any other engine (a streaming recogniser's own binary, a voice, a custom
//! NPU runner), as a program that reads one JSON request a line and writes
//! one JSON answer a line. It first writes `{"ready": true}`, once it can answer
//! at full speed, so loading is not counted as thinking:
//!
//! - recognise: `{"segment": 3, "from": 0, "pcm": "<base64 s16le>"}` gives
//!   `{"text": "...", "lang": "zh"}`; `pcm` is what is new since `from`,
//!   and with `"last": true` the segment is over
//! - stream: `{"stream": "<base64 s16le>"}`, sound right after the last, gives
//!   `{"new": "..."}`, the words it brought out; with `"last": true` also what
//!   was held back
//! - translate: `{"from": "zh", "to": "en", "source": "...", "committed": "...",
//!   "last": false}` gives `{"text": "...", "sure": 12}`, starting with `committed`, and the bytes of it
//!   it is sure of, if it can tell; unless
//!   `last` it may stop short of the end
//! - speak: `{"lang": "en", "text": "..."}` gives `{"first_ms": 80.0, "audio_ms": 900.0,
//!   "total_ms": 700.0, "stall_ms": 0.0}` (`Spoken`)

use super::{Heard, Recogniser, Speaker, Spoken, Streaming, Translation, Translator};
use crate::Lang;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// The longest answer read from an engine
const MOST: u64 = 1 << 20;

pub struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    segment: u64,
    sent: usize,
}

impl Process {
    /// `command`: the program and its arguments, separated by spaces
    pub fn start(command: &str) -> Result<Process, String> {
        let mut words = command.split_whitespace();
        let program = words.next().ok_or("an empty command")?;
        let mut child = Command::new(program)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        let input = child.stdin.take().ok_or("no input")?;
        let output = BufReader::new(child.stdout.take().ok_or("no output")?);
        let mut engine = Process { child, input, output, segment: u64::MAX, sent: 0 };
        match engine.answer()?["ready"].as_bool() {
            Some(true) => Ok(engine),
            _ => Err(format!("{program}: did not say it was ready")),
        }
    }

    fn ask(&mut self, request: Value) -> Result<Value, String> {
        writeln!(self.input, "{request}").and_then(|_| self.input.flush()).map_err(|e| e.to_string())?;
        self.answer()
    }

    fn answer(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        (&mut self.output).take(MOST).read_line(&mut line).map_err(|e| e.to_string())?;
        if !line.ends_with('\n') {
            return Err("the engine stopped or answered too much".into());
        }
        let answer: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        match answer["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(answer),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Recogniser for Process {
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
        if segment != self.segment {
            (self.segment, self.sent) = (segment, 0);
        }
        let from = self.sent.min(pcm.len());
        let bytes: Vec<u8> = pcm[from..].iter().flat_map(|s| s.to_le_bytes()).collect();
        let v = self.ask(json!({"segment": segment, "from": from, "pcm": B64.encode(bytes), "last": last}))?;
        self.sent = pcm.len();
        let text = v["text"].as_str().ok_or("no text")?.to_string();
        Ok(Heard { text, lang: serde_json::from_value(v["lang"].clone()).ok(), later: None })
    }
}

impl Streaming for Process {
    fn hear(&mut self, pcm: &[i16]) -> Result<String, String> {
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let v = self.ask(json!({"stream": B64.encode(bytes)}))?;
        v["new"].as_str().map(str::to_string).ok_or_else(|| "no words".into())
    }

    fn finish(&mut self) -> Result<String, String> {
        let v = self.ask(json!({"stream": "", "last": true}))?;
        v["new"].as_str().map(str::to_string).ok_or_else(|| "no words".into())
    }
}

impl Translator for Process {
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<Translation, String> {
        let v = self.ask(json!({"from": from, "to": to, "source": source, "committed": committed, "last": last}))?;
        let text = v["text"].as_str().ok_or("no text")?.to_string();
        let sure = usize::try_from(v["sure"].as_u64().unwrap_or(0)).unwrap_or(0).min(text.len());
        Ok(Translation { text, sure })
    }
}

impl Speaker for Process {
    fn speak(&mut self, lang: Lang, text: &str) -> Result<Spoken, String> {
        let v = self.ask(json!({"lang": lang, "text": text}))?;
        let ms = |name: &str| v[name].as_f64().filter(|ms| *ms >= 0.0).ok_or_else(|| format!("no {name}"));
        Ok(Spoken { first_ms: ms("first_ms")?, audio_ms: ms("audio_ms")?, total_ms: ms("total_ms")?, stall_ms: ms("stall_ms")? })
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_must_give_all_its_times() {
        let voice = |answer: &str| {
            let path = std::env::temp_dir().join(format!("voice-{}-{}", std::process::id(), answer.len()));
            std::fs::write(&path, format!("{{\"ready\":true}}\n{answer}\n")).unwrap();
            let spoken = Process::start(&format!("tail -n +1 -f {}", path.display())).unwrap().speak(Lang::En, "hi");
            std::fs::remove_file(path).unwrap();
            spoken
        };
        let all = r#"{"first_ms":80,"audio_ms":900,"total_ms":700,"stall_ms":0}"#;
        assert_eq!(voice(all), Ok(Spoken { first_ms: 80.0, audio_ms: 900.0, total_ms: 700.0, stall_ms: 0.0 }));
        assert!(voice(r#"{"first_ms":80,"audio_ms":900}"#).is_err());
        assert!(voice(r#"{"first_ms":80,"audio_ms":900,"total_ms":-1,"stall_ms":0}"#).is_err());
    }

    #[test]
    fn a_program_that_stops_is_an_error() {
        assert!(Process::start("true").is_err());
        let mut p = Process::start(r#"echo {"ready":true}"#).unwrap();
        assert!(p.translate(Lang::En, Lang::Zh, "hi", "", true).is_err());
    }
}
