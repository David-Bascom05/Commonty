//! Commonty's list of the models that read text in pictures. Each is its maker's own files, pinned to a commit and a SHA-256
use commonty_ai_runtime::list::ModelFile;

/// What finds the lines, what reads one, and the characters that one knows
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub licence: &'static str,
    pub finds: ModelFile,
    pub reads: ModelFile,
    pub letters: ModelFile,
}

impl Model {
    pub fn files(&self) -> [&ModelFile; 3] {
        [&self.finds, &self.reads, &self.letters]
    }
    /// What its text is kept under: another file that reads is another model
    pub fn hash(&self) -> &str {
        &self.reads.sha256
    }
}

fn file(url: &str, sha256: &str, size: u64) -> ModelFile {
    ModelFile { quant: "F32".into(), url: url.into(), sha256: sha256.into(), size, projector: None }
}

/// The default first
pub fn all() -> Vec<Model> {
    vec![Model {
        id: "pp-ocrv6-small",
        name: "PP-OCRv6 small",
        licence: "Apache-2.0",
        finds: file(
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx",
            "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
            9_880_512,
        ),
        reads: file(
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx",
            "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
            21_159_378,
        ),
        letters: file(
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml",
            "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1",
            150_579,
        ),
    }]
}
