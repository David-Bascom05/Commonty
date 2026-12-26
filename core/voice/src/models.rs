//! The models Dictation uses (docs/design/dictation.md, Models): until a
//! signed model list names them (`core/ai/runtime` list), the app carries
//! this short built-in set, each file pinned to a Hugging Face commit and a
//! SHA-256, so a changed file is refused, never loaded. The store checks every
//! byte as it arrives and again before every load.
use commonty_ai_runtime::fetch::Fetch;
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::{Error, Store};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// speech to text: Qwen3-ASR (30 languages, with its punctuation)
    Ears,
    /// the audio part of Qwen3-ASR (llama.cpp reads it beside the model): fetched and kept with `Ears`
    Projector,
    /// speech to text for the languages Qwen3-ASR lacks: Whisper, fetched only when one of them is chosen
    Whisper,
    /// clean-up and commands
    Brain,
    /// where speech is
    Voice,
    /// words while the person speaks: the streaming recogniser (X-ASR, the one of the live translator), four files fetched and kept
    /// together under `Hearing`; the computer dictates without it, only later
    Hearing,
    HearingDecoder,
    HearingJoiner,
    HearingTokens,
}

pub struct Wanted {
    pub role: Role,
    pub name: &'static str,
    pub licence: &'static str,
    pub file: ModelFile,
}

fn file(quant: &str, url: &str, sha256: &str, size: u64) -> ModelFile {
    ModelFile { quant: quant.into(), url: url.into(), sha256: sha256.into(), size, projector: None }
}

/// What a device downloads for Dictation, smallest useful set first.
pub fn built_in() -> Vec<Wanted> {
    vec![
        Wanted {
            role: Role::Ears,
            name: "Qwen3-ASR 0.6B",
            licence: "Apache-2.0",
            file: file(
                "Q8_0",
                "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/Qwen3-ASR-0.6B-Q8_0.gguf",
                "05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d",
                804_749_536,
            ),
        },
        Wanted {
            role: Role::Projector,
            name: "Qwen3-ASR 0.6B, its audio part",
            licence: "Apache-2.0",
            file: file(
                "Q8_0",
                "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf",
                "3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d",
                214_392_544,
            ),
        },
        Wanted {
            role: Role::Whisper,
            name: "Whisper large-v3-turbo",
            licence: "MIT",
            file: file(
                "Q5_0",
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
                "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
                574_041_195,
            ),
        },
        Wanted {
            role: Role::Voice,
            name: "Silero VAD 5.1.2",
            licence: "MIT",
            file: file(
                "F16",
                "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin",
                "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
                885_098,
            ),
        },
        Wanted {
            role: Role::Brain,
            name: "Qwen3.5 2B",
            licence: "Apache-2.0",
            file: file(
                "Q4_K_M",
                "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
                "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
                1_280_835_840,
            ),
        },
        // the streaming recogniser: X-ASR zh-en, chunks of 480 ms, in 8 bits as the sherpa-onnx project published it (docs/design/listen.md)
        Wanted { role: Role::Hearing, name: "X-ASR, words while you speak", licence: "Apache-2.0", file: file("INT8", &hear("encoder.int8.onnx"), "908596dcc137a73b95be908ca55e88caa1b3dbbe8027c171615f4b0609c5eb1e", 155_278_641) },
        Wanted { role: Role::HearingDecoder, name: "X-ASR, its decoder", licence: "Apache-2.0", file: file("F32", &hear("decoder.onnx"), "a1cbc9eac2d5e3fb6617a218c67ad6daaa7f4e0fd225f08b2c22ab0413c8c257", 11_309_084) },
        Wanted { role: Role::HearingJoiner, name: "X-ASR, its joiner", licence: "Apache-2.0", file: file("INT8", &hear("joiner.int8.onnx"), "aedb7fa697b2ab43f20499826fff7c997eea7d67db77be97769aeeeb726e63b3", 2_581_422) },
        Wanted { role: Role::HearingTokens, name: "X-ASR, its words", licence: "Apache-2.0", file: file("-", &hear("tokens.txt"), "b818a60878b9aae978cbb8ad594acbd403d76d1af2e31ef4197c84e2dbdba27c", 58_806) },
    ]
}

fn hear(name: &str) -> String {
    format!("https://huggingface.co/lorneluo/sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05/resolve/4b86b17a5b96dcf6026a73e2239271faa9d6f5df/{name}")
}

pub fn wanted(role: Role) -> Wanted {
    built_in().into_iter().find(|w| w.role == role).expect("every role has a model")
}

/// The files a role needs, in the order they are fetched: the speech model is two (its audio part beside it).
pub fn files(role: Role) -> Vec<Wanted> {
    match role {
        Role::Ears => vec![wanted(Role::Ears), wanted(Role::Projector)],
        Role::Hearing => vec![wanted(Role::Hearing), wanted(Role::HearingDecoder), wanted(Role::HearingJoiner), wanted(Role::HearingTokens)],
        other => vec![wanted(other)],
    }
}

/// Whether Whisper is needed for what the person speaks: a language the device is pinned to that Qwen3-ASR does not have.
/// (Detection, or no pinning, is Qwen3-ASR's: it names the language itself.)
pub fn needs_whisper(languages: &[String]) -> bool {
    languages.len() == 1 && !commonty_ai_runtime::asr_lang::supports(&languages[0])
}

/// The speech model and its audio part, checked, if the store holds both.
pub fn ears_ready(store: &Store) -> Option<(PathBuf, PathBuf)> {
    Some((ready(store, Role::Ears)?, ready(store, Role::Projector)?))
}

/// The streaming recogniser's four files (encoder, decoder, joiner, words), checked, if the store holds all of them.
pub fn hearing_ready(store: &Store) -> Option<[PathBuf; 4]> {
    Some([ready(store, Role::Hearing)?, ready(store, Role::HearingDecoder)?, ready(store, Role::HearingJoiner)?, ready(store, Role::HearingTokens)?])
}

/// The checked path of a role's model, if the store holds it (hashed again now).
pub fn ready(store: &Store, role: Role) -> Option<PathBuf> {
    store.checked(&wanted(role).file).ok()
}

/// Downloads a role's model (resuming), reporting bytes received.
pub fn get(store: &Store, role: Role, source: &dyn Fetch, progress: &mut dyn FnMut(u64)) -> Result<PathBuf, Error> {
    store.fetch(&wanted(role).file, source, progress)
}

/// Which files are missing here, for Settings and the first run.
pub fn missing(store: &Store) -> Vec<Role> {
    built_in().into_iter().filter(|w| store.path(&w.file).is_none()).map(|w| w.role).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai_runtime::fetch::FromFn;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voice-models-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn every_built_in_file_is_pinned_to_a_commit_and_a_hash() {
        for w in built_in() {
            let f = &w.file;
            assert_eq!(f.sha256.len(), 64, "{}", w.name);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            let rest = f.url.strip_prefix("https://huggingface.co/").unwrap();
            let commit = rest.split("/resolve/").nth(1).unwrap().split('/').next().unwrap();
            assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "{} is not pinned: {}", w.name, f.url);
            assert!(f.size > 50_000 && f.projector.is_none());
            assert!(!w.licence.is_empty());
        }
        let roles: Vec<Role> = built_in().iter().map(|w| w.role).collect();
        assert_eq!(roles, [Role::Ears, Role::Projector, Role::Whisper, Role::Voice, Role::Brain, Role::Hearing, Role::HearingDecoder, Role::HearingJoiner, Role::HearingTokens]);
    }

    #[test]
    fn a_missing_model_is_not_ready_and_a_wrong_download_is_refused() {
        let dir = tmp("a");
        let store = Store::new(&dir).unwrap();
        assert_eq!(missing(&store), [Role::Ears, Role::Projector, Role::Whisper, Role::Voice, Role::Brain, Role::Hearing, Role::HearingDecoder, Role::HearingJoiner, Role::HearingTokens]);
        assert!(ready(&store, Role::Voice).is_none());
        // a source that sends other bytes than the pinned file: refused, nothing kept
        let lie = FromFn(|_: &str| Ok(vec![7u8; 885_098]));
        assert!(get(&store, Role::Voice, &lie, &mut |_| {}).is_err());
        assert!(ready(&store, Role::Voice).is_none());
        assert_eq!(store.held().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_speech_model_is_two_files_and_whisper_is_for_the_languages_it_lacks() {
        let f: Vec<Role> = files(Role::Ears).iter().map(|w| w.role).collect();
        assert_eq!(f, [Role::Ears, Role::Projector]);
        assert_eq!(files(Role::Whisper).len(), 1);
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(!needs_whisper(&s(&[])), "detection is Qwen's");
        assert!(!needs_whisper(&s(&["en"])) && !needs_whisper(&s(&["zh"])) && !needs_whisper(&s(&["ja"])));
        assert!(needs_whisper(&s(&["sw"])) && needs_whisper(&s(&["is"])), "Swahili and Icelandic are Whisper's");
        assert!(!needs_whisper(&s(&["en", "sw"])), "several are detected, by Qwen");
    }
}
