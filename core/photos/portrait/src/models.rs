//! Which models Portrait finds people with: each a file named by its hash and
//! its size. All are Google's MediaPipe models, Apache-2.0, code and weights
//! (docs/internal/photos-portrait-models.md). None is in the repository: a
//! device fetches them once, and a file whose bytes are others is never read.
use crate::find::Models;
use crate::net::Net;
use sha2::{Digest, Sha256};

/// A model's file, as the store of models on a device is asked for it.
#[derive(Clone, Copy, Debug)]
pub struct File { pub name: &'static str, pub url: &'static str, pub sha256: &'static str, pub size: u64 }

pub const FACES: File = File { name: "blaze_face_full_range.tflite", size: 1_083_786,
    url: "https://huggingface.co/litert-community/MediaPipe-FaceDetector-BlazeFace-Full-Range/resolve/6bc74b6a14695b84caafcfb763b14ee633f02f60/blaze_face_full_range.tflite",
    sha256: "3698b18f063835bc609069ef052228fbe86d9c9a6dc8dcb7c7c2d69aed2b181b" };
pub const FACE: File = File { name: "face_landmarker.task", size: 3_758_596,
    url: "https://huggingface.co/litert-community/MediaPipe-FaceLandmarker/resolve/cfb66f449dc5cb9f8dada3d52174d4cdae1c9ef1/face_landmarker.task",
    sha256: "64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff" };
pub const PARTS: File = File { name: "selfie_multiclass_256x256.tflite", size: 16_371_837,
    url: "https://huggingface.co/litert-community/MediaPipe-ImageSegmenter-Selfie-Multiclass/resolve/c7b7e9e0f1e73c10a12114379077b5257e60c25c/selfie_multiclass_256x256.tflite",
    sha256: "c6748b1253a99067ef71f7e26ca71096cd449baefa8f101900ea23016507e0e0" };
pub const BODY: File = File { name: "pose_landmarker_full.task", size: 9_398_198,
    url: "https://huggingface.co/litert-community/MediaPipe-PoseLandmarker-Full/resolve/e356612f3ba14ec42a14f14d0d7d0a14d450de59/pose_landmarker_full.task",
    sha256: "4eaa5eb7a98365221087693fcc286334cf0858e2eb6e15b506aa4a7ecdcec4ad" };
/// All of them, about 31 MB.
pub const ALL: [File; 4] = [FACES, FACE, PARTS, BODY];

impl File {
    /// Whether these are its bytes, every one of them.
    pub fn holds(&self, bytes: &[u8]) -> Result<(), String> {
        let hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        if bytes.len() as u64 == self.size && hash == self.sha256 { Ok(()) } else { Err(format!("{} is not the file it should be", self.name)) }
    }
}

/// A file of a bundle that is stored as it is: a ZIP without compression, as
/// those two are. Read from its directory at the end, every place checked.
pub fn within<'a>(zip: &'a [u8], name: &str) -> Result<&'a [u8], String> {
    let bad = || "a bundle of models that cannot be read".to_string();
    let n = |at: usize, len: usize| zip.get(at..at + len).map(|b| b.iter().rev().fold(0usize, |a, &b| a << 8 | usize::from(b))).ok_or_else(bad);
    let end = (0..=zip.len().checked_sub(22).ok_or_else(bad)?).rev().take(65_558).find(|&i| zip[i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let (many, mut at) = (n(end + 10, 2)?, n(end + 16, 4)?);
    for _ in 0..many {
        if zip.get(at..at + 4) != Some(b"PK\x01\x02") { return Err(bad()); }
        let (way, size, long, extra, note, from) = (n(at + 10, 2)?, n(at + 20, 4)?, n(at + 28, 2)?, n(at + 30, 2)?, n(at + 32, 2)?, n(at + 42, 4)?);
        if zip.get(at + 46..at + 46 + long) == Some(name.as_bytes()) {
            if way != 0 { return Err(bad()); }
            let body = from + 30 + n(from + 26, 2)? + n(from + 28, 2)?;
            return zip.get(body..body + size).ok_or_else(bad);
        }
        at += 46 + long + extra + note;
    }
    Err(bad())
}

impl Models {
    /// From the four files' bytes, in `ALL`'s order. One that does not match
    /// its hash is not read.
    pub fn read(files: [&[u8]; 4]) -> Result<Models, String> {
        for (f, b) in ALL.iter().zip(files) { f.holds(b)?; }
        let [faces, face, parts, body] = files;
        Ok(Models {
            faces: Net::read(faces)?,
            near: Net::read(within(face, "face_detector.tflite")?)?,
            points: Net::read(within(face, "face_landmarks_detector.tflite")?)?,
            parts: Net::read(parts)?,
            bodies: Net::read(within(body, "pose_detector.tflite")?)?,
            joints: Net::read(within(body, "pose_landmarks_detector.tflite")?)?,
        })
    }
}
