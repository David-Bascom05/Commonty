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
    /// speech to text
    Ears,
    /// clean-up and commands
    Brain,
    /// where speech is
    Voice,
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
    ]
}

pub fn wanted(role: Role) -> Wanted {
    built_in().into_iter().find(|w| w.role == role).expect("every role has a model")
}

/// The checked path of a role's model, if the store holds it (hashed again now).
pub fn ready(store: &Store, role: Role) -> Option<PathBuf> {
    store.checked(&wanted(role).file).ok()
}

/// Downloads a role's model (resuming), reporting bytes received.
pub fn get(store: &Store, role: Role, source: &dyn Fetch, progress: &mut dyn FnMut(u64)) -> Result<PathBuf, Error> {
    store.fetch(&wanted(role).file, source, progress)
}

/// Which roles are missing here, for Settings and the first run.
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
            assert!(f.size > 100_000 && f.projector.is_none());
            assert!(!w.licence.is_empty());
        }
        let roles: Vec<Role> = built_in().iter().map(|w| w.role).collect();
        assert_eq!(roles, [Role::Ears, Role::Voice, Role::Brain]);
    }

    #[test]
    fn a_missing_model_is_not_ready_and_a_wrong_download_is_refused() {
        let dir = tmp("a");
        let store = Store::new(&dir).unwrap();
        assert_eq!(missing(&store), [Role::Ears, Role::Voice, Role::Brain]);
        assert!(ready(&store, Role::Voice).is_none());
        // a source that sends other bytes than the pinned file: refused, nothing kept
        let lie = FromFn(|_: &str| Ok(vec![7u8; 885_098]));
        assert!(get(&store, Role::Voice, &lie, &mut |_| {}).is_err());
        assert!(ready(&store, Role::Voice).is_none());
        assert_eq!(store.held().len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
