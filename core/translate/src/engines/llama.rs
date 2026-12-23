//! Models served by llama.cpp's `llama-server` on this device (loopback
//! only): Hy-MT for translation, Qwen3-ASR re-run over the segment's audio
//! for recognition. The app links the engine instead; the benchmark uses the
//! server so a phone needs only the engine's own binaries.

use super::{Heard, Recogniser, Translation, Translator};
use crate::Lang;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};

fn post(base: &str, path: &str, body: &Value) -> Result<Value, String> {
    let text = ureq::post(format!("{base}{path}"))
        .header("content-type", "application/json")
        .send(body.to_string())
        .map_err(|e| format!("{path}: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))
}

/// Only this device: audio and words never leave it
pub fn loopback(base: &str) -> Result<String, String> {
    let rest = base.strip_prefix("http://").ok_or("an engine's address is http:// on this device")?;
    let port = ["127.0.0.1:", "localhost:", "[::1]:"].iter().find_map(|h| rest.trim_end_matches('/').strip_prefix(h));
    match port {
        Some(p) if p.parse::<u16>().is_ok() => Ok(base.trim_end_matches('/').to_string()),
        _ => Err(format!("{base} is not on this device")),
    }
}

/// The request Hy-MT's model card gives for each direction
pub fn instruction(from: Lang, to: Lang, source: &str) -> String {
    match (from, to) {
        (Lang::Zh, _) => format!("将以下文本翻译为英语，注意只需要输出翻译后的结果，不要额外解释：\n\n{source}"),
        _ => format!("将以下文本翻译为中文，注意只需要输出翻译后的结果，不要额外解释：\n\n{source}"),
    }
}

pub struct Mt {
    base: String,
}

impl Mt {
    pub fn new(base: &str) -> Result<Mt, String> {
        Ok(Mt { base: loopback(base)? })
    }
}

impl Translator for Mt {
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, _last: bool) -> Result<Translation, String> {
        let messages = json!([{"role": "user", "content": instruction(from, to, source)}]);
        let prompt = post(&self.base, "/apply-template", &json!({"messages": messages}))?["prompt"]
            .as_str()
            .ok_or("no prompt from the template")?
            .to_string();
        // the answer is begun with what has been said, and the model goes on
        let body = json!({
            "prompt": prompt + committed,
            "n_predict": 16 + 3 * source.chars().count().min(400),
            "temperature": 0,
            "cache_prompt": true,
        });
        let rest = post(&self.base, "/completion", &body)?["content"].as_str().ok_or("no translation")?.to_string();
        Ok(format!("{committed}{}", rest.trim_end()).into())
    }
}

/// Qwen3-ASR answers "language Chinese<asr_text>words"
pub fn parse_asr(answer: &str) -> Heard {
    let (head, text) = answer.split_once("<asr_text>").unwrap_or(("", answer));
    let lang = match head.trim().strip_prefix("language ") {
        Some("Chinese") => Some(Lang::Zh),
        Some("English") => Some(Lang::En),
        _ => None,
    };
    Heard { text: text.trim().to_string(), lang, later: None }
}

/// A 16 kHz mono 16-bit WAV of `pcm`
pub fn wav(pcm: &[i16]) -> Vec<u8> {
    let data = pcm.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub struct Asr {
    base: String,
}

impl Asr {
    pub fn new(base: &str) -> Result<Asr, String> {
        Ok(Asr { base: loopback(base)? })
    }
}

impl Recogniser for Asr {
    fn recognise(&mut self, _segment: u64, pcm: &[i16], _last: bool) -> Result<Heard, String> {
        let body = json!({
            "messages": [{"role": "user", "content": [{"type": "input_audio", "input_audio": {"data": B64.encode(wav(pcm)), "format": "wav"}}]}],
            "temperature": 0,
            "max_tokens": 32 + pcm.len() / 1600,
        });
        let v = post(&self.base, "/v1/chat/completions", &body)?;
        v["choices"][0]["message"]["content"].as_str().map(parse_asr).ok_or_else(|| "no words from the recogniser".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_device() {
        assert!(loopback("http://127.0.0.1:8081/").is_ok());
        assert!(loopback("http://[::1]:8081").is_ok());
        for elsewhere in ["http://example.com:80", "https://127.0.0.1:1", "http://127.0.0.1.example.com:80", "http://127.0.0.1:80@example.com", "http://localhost:80/x"] {
            assert!(loopback(elsewhere).is_err(), "{elsewhere}");
        }
    }

    #[test]
    fn reads_the_recognisers_answer() {
        assert_eq!(parse_asr("language Chinese<asr_text>你好。"), Heard { text: "你好。".into(), lang: Some(Lang::Zh), later: None });
        assert_eq!(parse_asr("language None<asr_text>"), Heard { text: String::new(), ..Heard::default() });
        assert_eq!(parse_asr(" plain words "), Heard { text: "plain words".into(), ..Heard::default() });
    }

    #[test]
    fn a_wav_of_the_samples() {
        let w = wav(&[1, -2]);
        assert_eq!(w.len(), 48);
        assert_eq!(&w[44..], [1, 0, 254, 255]);
    }
}
