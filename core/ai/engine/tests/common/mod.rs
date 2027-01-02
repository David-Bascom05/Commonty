//! Shared by the engine's tests: the pinned test models, fetched once into the
//! build directory and checked against their hashes (a changed file is
//! refused, never used), or handed in by the Nix check, whose sandbox has no
//! network.
#![allow(dead_code)]
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

pub const WHISPER_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
pub const WHISPER_SHA: &str = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";
pub const CHAT_URL: &str = "https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/main/SmolLM2-135M-Instruct-Q8_0.gguf";
pub const CHAT_SHA: &str = "5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83";

pub fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A file by its hash: from the variable `env`, or fetched once
pub fn pinned(env: &str, file: &str, url: &str, sha: &str) -> PathBuf {
    if let Ok(given) = std::env::var(env) {
        let path = PathBuf::from(given);
        assert_eq!(sha_hex(&std::fs::read(&path).unwrap()), sha, "the given model is not the pinned file");
        return path;
    }
    // one test fetches it, the others wait: two writing the same file took it from under each other
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join(file);
    if let Ok(b) = std::fs::read(&path) {
        if sha_hex(&b) == sha {
            return path;
        }
        std::fs::remove_file(&path).unwrap();
    }
    let mut body = Vec::new();
    ureq::get(url).call().expect("model download").into_body().into_reader().read_to_end(&mut body).unwrap();
    assert_eq!(sha_hex(&body), sha, "the downloaded model is not the pinned file");
    let tmp = path.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&tmp, &body).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
    path
}

pub const VAD_URL: &str = "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";
pub const VAD_SHA: &str = "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf";

pub fn vad_model() -> PathBuf {
    pinned("COMMONTY_TEST_VAD_MODEL", "ggml-silero-v5.1.2.bin", VAD_URL, VAD_SHA)
}

pub fn sam_model() -> PathBuf {
    use commonty_ai_engine::sam;
    pinned("COMMONTY_TEST_SAM_MODEL", "sam2.1_hiera_tiny.pt", sam::SIZES[0].url, sam::SIZES[0].sha256)
}
/// the size above it
pub fn sam_base_model() -> PathBuf {
    use commonty_ai_engine::sam;
    pinned("COMMONTY_TEST_SAM_BASE_MODEL", "sam2.1_hiera_base_plus.pt", sam::SIZES[1].url, sam::SIZES[1].sha256)
}

pub fn owl_model() -> PathBuf {
    use commonty_ai_engine::owl;
    pinned("COMMONTY_TEST_OWL_MODEL", "owlv2-base-patch16-ensemble.safetensors", owl::URL, owl::SHA256)
}

pub fn owl_pieces() -> PathBuf {
    use commonty_ai_engine::owl;
    pinned("COMMONTY_TEST_OWL_PIECES", "owlv2-merges.txt", owl::PIECES_URL, owl::PIECES_SHA256)
}

pub fn whisper_model() -> PathBuf {
    pinned("COMMONTY_TEST_WHISPER_MODEL", "ggml-tiny.en.bin", WHISPER_URL, WHISPER_SHA)
}

/// One model answers at a time: each uses every core, and several at once only wait for each other.
pub fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn chat_model() -> PathBuf {
    pinned("COMMONTY_TEST_CHAT_MODEL", "smollm2-135m-q8.gguf", CHAT_URL, CHAT_SHA)
}

/// This test program again, running its test `the_engine` alone: with what the test harness prints sent to the
/// errors, and the engine's answers, which that test writes to descriptor 3, read where the app reads them
pub fn as_engine() -> std::process::Command {
    let mut c = std::process::Command::new("sh");
    c.args(["-c", "exec \"$0\" \"$@\" 3>&1 1>&2"]).arg(std::env::current_exe().unwrap());
    c.args(["--exact", "the_engine", "--nocapture"]).env(ENGINE, "1");
    c
}
const ENGINE: &str = "COMMONTY_TEST_ENGINE";

/// What `the_engine` writes to, None in an ordinary run of the tests
pub fn engine_out() -> Option<std::fs::File> {
    std::env::var_os(ENGINE)?;
    Some(std::fs::OpenOptions::new().write(true).open("/dev/fd/3").unwrap())
}

/// the public-domain sample: 16 kHz mono, 11 s
pub fn jfk() -> Vec<f32> {
    let wav = include_bytes!("../data/jfk.wav");
    wav[44..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

pub fn words(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

/// Qwen3-ASR-0.6B at one pinned commit of ggml-org's conversion: the model and its audio part (what llama.cpp's `mtmd` reads).
pub const ASR_COMMIT: &str = "b98bf4381df3b400b929dcaff0dc83b6dafe221b";
pub const ASR_SHA: &str = "05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d";
pub const ASR_PROJECTOR_SHA: &str = "3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d";

pub fn asr_model() -> PathBuf {
    let url = format!("https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/{ASR_COMMIT}/Qwen3-ASR-0.6B-Q8_0.gguf");
    pinned("COMMONTY_TEST_ASR_MODEL", "Qwen3-ASR-0.6B-Q8_0.gguf", &url, ASR_SHA)
}

pub fn asr_projector() -> PathBuf {
    let url = format!("https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/{ASR_COMMIT}/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf");
    pinned("COMMONTY_TEST_ASR_PROJECTOR", "mmproj-Qwen3-ASR-0.6B-Q8_0.gguf", &url, ASR_PROJECTOR_SHA)
}

// Networks that look at a picture, each its maker's own ONNX file
pub fn face_finder() -> PathBuf {
    pinned("COMMONTY_TEST_FACE_FINDER", "finder.onnx", "https://huggingface.co/metrika-labs/FaceDetector-medium/resolve/c5daea0ecaa32d8234011081983b379c7d7a17dd/model.onnx", "e889c2c549dd275d81243a82b505db3ed4240ec3f2f3b1eb46eb847dcf3c3bdd")
}
pub fn face_points() -> PathBuf {
    pinned("COMMONTY_TEST_FACE_POINTS", "points.onnx", "https://huggingface.co/naklitechie/face-landmarks-onnx/resolve/575c33816c840c5b156398adb485e4f8d138adc2/face_landmarks.onnx", "f38c3321ceffbc9e95103480ad38cc3f52e7e1bde2bcee7cd9355d0b9138ac0c")
}
pub fn sface() -> PathBuf {
    pinned("COMMONTY_TEST_SFACE", "sface.onnx", "https://huggingface.co/opencv/face_recognition_sface/resolve/3d7082438a6e4551e840c9b2bb60b71e8da4b524/face_recognition_sface_2021dec.onnx", "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79")
}
pub fn auraface() -> PathBuf {
    pinned("COMMONTY_TEST_AURAFACE", "auraface.onnx", "https://huggingface.co/fal/AuraFace-v1/resolve/af6d057c9b0ec4071d4c49c80e3539258798b609/glintr100.onnx", "a7933ea5330113b01c9b60351d8f4c33003f145d8470ac5f0e52ee2effe25c60")
}

/// PP-OCRv6 small, its two networks and its characters, at the commits the app pins them to
pub const FINDS_URL: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx";
pub const FINDS_SHA: &str = "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e";
pub const READS_URL: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx";
pub const READS_SHA: &str = "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634";
pub const LETTERS_URL: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml";
pub const LETTERS_SHA: &str = "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1";

/// What finds lines, what reads one, and the characters
pub fn reading_model() -> [PathBuf; 3] {
    [
        pinned("COMMONTY_TEST_TEXT_FINDS", "pp-ocrv6-small-det.onnx", FINDS_URL, FINDS_SHA),
        pinned("COMMONTY_TEST_TEXT_READS", "pp-ocrv6-small-rec.onnx", READS_URL, READS_SHA),
        pinned("COMMONTY_TEST_TEXT_LETTERS", "pp-ocrv6-small-rec.yml", LETTERS_URL, LETTERS_SHA),
    ]
}
/// The two networks by themselves: both take a picture of any size
pub fn text_finder() -> PathBuf { pinned("COMMONTY_TEST_TEXT_FINDS", "pp-ocrv6-small-det.onnx", FINDS_URL, FINDS_SHA) }
pub fn text_reader() -> PathBuf { pinned("COMMONTY_TEST_TEXT_READS", "pp-ocrv6-small-rec.onnx", READS_URL, READS_SHA) }
