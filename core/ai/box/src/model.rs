//! The models a box may run: gpt-oss-20b (docs/design/ai.md, The model
//! list, general), and a device's own where a box has not the memory for it.
use commonty_ai_device::models::{self, Model};
use commonty_ai_runtime::list::ModelFile;

const GIB: u64 = 1 << 30;

/// The better one first
pub fn all() -> Vec<Model> {
    #[cfg(feature = "testing")]
    if models::INSTEAD.get().is_some() {
        return models::all();
    }
    let mut all = vec![Model {
        id: "gpt-oss-20b",
        name: "gpt-oss 20B",
        licence: "Apache-2.0",
        file: ModelFile {
            quant: "MXFP4".into(),
            url: "https://huggingface.co/ggml-org/gpt-oss-20b-GGUF/resolve/41e8a94d15d62070b36cf4553a0250717ecf46b8/gpt-oss-20b-MXFP4.gguf".into(),
            sha256: "27cd6c432c7672cb812a92f611cf3ba7bbc35928262bb1e1253ff4ee6ae35901".into(),
            size: 12_109_566_624,
            projector: None,
        },
        rank: 80,
        temperature: 1.0,
        top_p: 1.0,
        gpu_memory: 14 * GIB,
        ram: 14 * GIB,
    }];
    all.extend(models::all());
    all
}

/// The best model for a box with `ram` bytes: it takes at most half, the
/// rest is for the box's services and members' computers
pub fn suits(ram: u64) -> Option<Model> {
    all().into_iter().find(|m| m.ram * 2 <= ram)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_gets_the_best_model_that_leaves_half_its_memory() {
        // a box says a little less than what is in it
        let id = |gib: u64| suits(gib * GIB).map(|m| m.id);
        assert_eq!(id(31), Some("gpt-oss-20b"));
        assert_eq!(id(27), Some("qwen3.5-4b"));
        assert_eq!(id(7), Some("qwen3.5-2b"));
        assert_eq!(id(4), None);
    }

    #[test]
    fn its_file_is_pinned() {
        let m = &all()[0];
        assert_eq!((m.file.sha256.len(), m.licence), (64, "Apache-2.0"));
        assert!(m.file.url.contains("/resolve/41e8a94d15d62070b36cf4553a0250717ecf46b8/"));
    }
}
