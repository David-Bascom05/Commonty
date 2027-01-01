//! Commonty's list of the models that tell faces apart, and the two files
//! each of them stands on: one finds faces, one finds the eyes, the nose and
//! the mouth, by which a face is put straight. Each is its maker's own file,
//! pinned to a commit and a SHA-256.
use crate::Likeness;
use commonty_ai_runtime::list::ModelFile;
use serde::{Deserialize, Serialize};

/// How a model wants its picture: the order of the colours, and what is
/// taken from each number and what it is divided by
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Wants {
    pub red_first: bool,
    pub less: f32,
    pub over: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub licence: &'static str,
    pub file: ModelFile,
    pub wants: Wants,
    pub likeness: Likeness,
}

fn file(url: &str, sha256: &str, size: u64) -> ModelFile {
    ModelFile { quant: "F32".into(), url: url.into(), sha256: sha256.into(), size, projector: None }
}

/// Where faces are: SCRFD's form, trained anew by Metrika Labs on Open Images
pub fn finder() -> ModelFile {
    file(
        "https://huggingface.co/metrika-labs/FaceDetector-medium/resolve/c5daea0ecaa32d8234011081983b379c7d7a17dd/model.onnx",
        "e889c2c549dd275d81243a82b505db3ed4240ec3f2f3b1eb46eb847dcf3c3bdd",
        2_648_835,
    )
}

/// A face's points: Google's Face Mesh V2, the same weights Portrait uses
pub fn points() -> ModelFile {
    file(
        "https://huggingface.co/naklitechie/face-landmarks-onnx/resolve/575c33816c840c5b156398adb485e4f8d138adc2/face_landmarks.onnx",
        "f38c3321ceffbc9e95103480ad38cc3f52e7e1bde2bcee7cd9355d0b9138ac0c",
        4_920_995,
    )
}

/// The default first. Their likeness is measured (docs/design/photos-people.md): of 100,000 pairs of two people one is
/// as like as `surely`, of 1,000 one as `maybe`
pub fn all() -> Vec<Model> {
    vec![
        Model {
            id: "auraface",
            name: "AuraFace",
            licence: "Apache-2.0",
            file: file(
                "https://huggingface.co/fal/AuraFace-v1/resolve/af6d057c9b0ec4071d4c49c80e3539258798b609/glintr100.onnx",
                "a7933ea5330113b01c9b60351d8f4c33003f145d8470ac5f0e52ee2effe25c60",
                260_694_151,
            ),
            wants: Wants { red_first: true, less: 127.5, over: 127.5 },
            likeness: Likeness { surely: 0.41, maybe: 0.3 },
        },
        Model {
            id: "sface",
            name: "SFace",
            licence: "Apache-2.0",
            file: file(
                "https://huggingface.co/opencv/face_recognition_sface/resolve/3d7082438a6e4551e840c9b2bb60b71e8da4b524/face_recognition_sface_2021dec.onnx",
                "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79",
                38_696_353,
            ),
            // the file has its own sums for the range in it
            wants: Wants { red_first: true, less: 0.0, over: 1.0 },
            likeness: Likeness { surely: 0.5, maybe: 0.38 },
        },
    ]
}

pub fn by_id(id: &str) -> Option<Model> {
    all().into_iter().find(|m| m.id == id)
}
