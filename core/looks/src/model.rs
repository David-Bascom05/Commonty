//! The model's two networks: one turns pictures, the other words, into
//! vectors that lie near each other where the picture shows the words.
use crate::picture;
use crate::pieces::Pieces;
use crate::vectors::{Small, small};
use commonty_ai_engine::looks::Looks;
use std::path::Path;

/// What a line is said as: the model was taught with lines about pictures
pub struct Words {
    net: Looks,
    pieces: Pieces,
}

impl Words {
    pub fn open(file: &Path, threads: usize) -> Result<Words, String> {
        let mut net = Looks::open(file, false, threads).map_err(|e| e.to_string())?;
        if !net.words {
            return Err("this is the pictures' network".into());
        }
        let pieces = Pieces::read(&net.pieces().map_err(|e| e.to_string())?).ok_or("no word pieces")?;
        Ok(Words { net, pieces })
    }

    pub fn pieces(&self, line: &str) -> Vec<i32> {
        self.pieces.line(line, self.net.long)
    }

    pub fn vector(&mut self, line: &str) -> Result<Small, String> {
        let ids = self.pieces(line);
        small(&self.net.words(&ids).map_err(|e| e.to_string())?).ok_or_else(|| "no vector".into())
    }
}

pub struct Pictures {
    net: Looks,
}

impl Pictures {
    pub fn open(file: &Path, gpu: bool, threads: usize) -> Result<Pictures, String> {
        let net = Looks::open(file, gpu, threads).map_err(|e| e.to_string())?;
        if net.words { Err("this is the words' network".into()) } else { Ok(Pictures { net }) }
    }

    /// The vector of a picture file (JPEG, PNG, WebP, GIF)
    pub fn vector(&mut self, file: &[u8]) -> Result<Small, String> {
        let side = self.net.long.isqrt() * self.net.patch;
        let patches = picture::patches(&picture::decode(file)?, side, self.net.patch)?;
        small(&self.net.picture(&patches).map_err(|e| e.to_string())?).ok_or_else(|| "no vector".into())
    }
}
