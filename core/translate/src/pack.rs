//! The models' files: what they are, how large, their hashes, and under what
//! licence. The list is part of the app, so the app's own signature covers it
//! and a file from anywhere can be checked against it. Where the files are
//! fetched from is the app's business.

use crate::{Error, Options};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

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
    /// only with `Options::speakers`
    Speakers,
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
    speakers: u64,
}

pub fn pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| serde_json::from_str(include_str!("../pack/pack.json")).expect("pack.json is the crate's own, and a test reads it"))
}

/// The words of a licence named in the pack
pub fn licence_text(licence: &str) -> Option<&'static str> {
    (licence == "Apache-2.0").then_some(include_str!("../pack/apache-2.0.txt"))
}

impl Pack {
    /// The files these options need
    pub fn files(&self, options: Options) -> impl Iterator<Item = &File> {
        self.files.iter().filter(move |f| f.part != Part::Speakers || options.speakers)
    }

    /// Memory the loaded models take
    pub fn memory_mb(&self, options: Options) -> u64 {
        self.memory_mb.listen + self.memory_mb.translate + if options.speakers { self.memory_mb.speakers } else { 0 }
    }

    /// Are they all there, by name and size? Quick: `Engine::load` asks it.
    pub fn present(&self, folder: &Path, options: Options) -> Result<(), Error> {
        for f in self.files(options) {
            let there = std::fs::metadata(folder.join(&f.name)).is_ok_and(|m| m.is_file() && m.len() == f.size);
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
