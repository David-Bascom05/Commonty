//! The models' files: what they are, how large, their hashes, and under what
//! licence. The list is part of the app, so the app's own signature covers it
//! and a file from anywhere can be checked against it. Where the files are
//! fetched from is the app's business.

use crate::Error;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    /// goes up when any file changes
    pub version: u32,
    pub files: Vec<File>,
    memory_mb: Memory,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// its name in the folder given to `Engine::load`
    pub name: String,
    pub size: u64,
    /// in hexadecimal
    pub sha256: String,
    pub part: Part,
    /// a `Model`'s name
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Listen,
    Translate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub source: String,
    /// `licence_text` has the words
    pub licence: String,
    /// its authors' own words, to be shown above the licence's
    #[serde(default)]
    pub notice: String,
    /// what is different from its authors' files: Apache-2.0 asks to say so
    pub changed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Memory {
    listen: u64,
    translate: u64,
}

pub fn pack() -> Pack {
    serde_json::from_str(include_str!("../pack/pack.json")).expect("pack.json is the crate's own, and a test reads it")
}

/// Written text needs no ears: the pack without the speech files, and with the same translator
pub fn text() -> Pack {
    let all = pack();
    let files: Vec<File> = all.files.into_iter().filter(|f| f.part == Part::Translate).collect();
    let models = all.models.into_iter().filter(|m| files.iter().any(|f| f.model == m.name)).collect();
    Pack { version: all.version, memory_mb: Memory { listen: 0, ..all.memory_mb }, files, models }
}

/// The translator for a device too small for the one in the pack: the same
/// model, its weights of three values (docs/design/translator-app.md, A smaller
/// model). `packed` is its makers' own file; `unpack` makes `file` of it
pub struct Small {
    /// the makers' folder, at one version of it; its name follows
    pub address: &'static str,
    pub packed: File,
    pub file: File,
    pub model: Model,
}

pub fn small() -> Small {
    serde_json::from_str(include_str!("../pack/small.json")).map(|(packed, file, model)| Small {
        address: "https://huggingface.co/tencent/Hy-MT2-1.8B-1.25Bit-GGUF/resolve/3f2fe202e781633b8c0210a88e6961719e76213e/",
        packed,
        file,
        model,
    }).expect("small.json is the crate's own, and a test reads it")
}

/// The words of a licence named in the pack
pub fn licence_text(licence: &str) -> Option<&'static str> {
    (licence == "Apache-2.0").then_some(include_str!("../pack/apache-2.0.txt"))
}

impl Pack {
    /// Memory the loaded models take
    pub fn memory_mb(&self) -> u64 {
        self.memory_mb.listen + self.memory_mb.translate
    }

    /// Are they all there, by name and size? Quick: `Engine::load` asks it.
    pub fn present(&self, folder: &Path) -> Result<(), Error> {
        for f in &self.files {
            let there = std::fs::metadata(folder.join(&f.name))
                .is_ok_and(|m| m.is_file() && m.len() == f.size);
            if !there {
                return Err(Error::Models { file: f.name.clone() });
            }
        }
        Ok(())
    }
}

impl File {
    /// Is the file at `path` this one, to the last byte? Reads all of it:
    /// to be asked once, when it has been fetched, before it gets its name.
    pub fn check(&self, path: &Path) -> Result<(), Error> {
        let wrong = || Error::Models { file: self.name.clone() };
        let mut from = std::fs::File::open(path).map_err(|_| wrong())?;
        if from.metadata().map_err(|_| wrong())?.len() != self.size {
            return Err(wrong());
        }
        let (mut hash, mut part) = (Sha256::new(), vec![0; 1 << 20]);
        loop {
            match from.read(&mut part).map_err(|_| wrong())? {
                0 => break,
                n => hash.update(&part[..n]),
            }
        }
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got == self.sha256 { Ok(()) } else { Err(wrong()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_small_one_is_pinned_twice_and_fits_its_licence() {
        let s = small();
        for f in [&s.packed, &s.file] {
            assert!(f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit()) && f.model == s.model.name && f.part == Part::Translate);
        }
        assert!(s.packed.name != s.file.name && s.file.name != text().files[0].name, "three files that may stand in one folder");
        assert!(licence_text(&s.model.licence).is_some() && !s.model.notice.is_empty());
        // one version of the makers' folder, not whatever is there today
        assert!(s.address.starts_with("https://") && s.address.trim_end_matches('/').rsplit('/').next().unwrap().len() == 40);
    }

    #[test]
    fn the_text_pack_is_the_translator_the_whole_one_has_and_no_ears() {
        let (all, text) = (pack(), text());
        assert!(text.files.iter().all(|f| all.files.contains(f) && f.part == Part::Translate) && text.files.len() == 1);
        assert!(text.models.len() == 1 && text.memory_mb() < all.memory_mb());
    }
}
