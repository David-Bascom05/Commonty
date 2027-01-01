//! The model's two files, as `convert.py` makes them from Google's SigLIP 2
//! B/32, 256 px (`google/siglip2-base-patch32-256`, Apache-2.0), in
//! Commonty's own release files: each is known by its hash, wherever it
//! comes from. What was measured of it: docs/design/photos-search.md.
use crate::index::Model;
use commonty_ai_runtime::list::ModelFile;

const AT: &str = "https://github.com/David-Bascom05/Commonty/releases/download/looks-models-1/";

/// The models this one came after, by the first 8 bytes of their pictures' hash: their numbers are of no use any more
pub const RETIRED: &[[u8; 8]] = &[];

/// The two files, and how many numbers each gives
#[derive(Clone, Debug)]
pub struct Files {
    pub pictures: ModelFile,
    pub words: ModelFile,
    pub wide: u16,
}

impl Files {
    /// What the numbers of these files are kept under: never compared with another model's
    pub fn model(&self) -> Model {
        let mut id = [0; 8];
        id.iter_mut().zip(hex::decode(&self.pictures.sha256).unwrap_or_default()).for_each(|(to, b)| *to = b);
        Model { id, wide: self.wide }
    }
}

fn file(name: &str, sha256: &str, size: u64) -> ModelFile {
    ModelFile { quant: "Q8_0".into(), url: format!("{AT}{name}"), sha256: sha256.into(), size, projector: None }
}

pub fn files() -> Files {
    Files {
        pictures: file("pictures.gguf", "cbd387713be8f256dc3ade9ad2683b8968374b477cc4956d64e6b36bfcfb0a62", 107_932_480),
        words: file("words.gguf", "789f07f517e85def000f5766535b9b9ee7a6db1b0261df20c8fba48d1c995c7e", 303_160_096),
        wide: 768,
    }
}
