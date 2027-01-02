# The small models the AI tests run, by hash: the test sandbox has no network
# (core/ai/engine/tests/common/mod.rs names the same files)
{ fetchurl }:
{
  whisper = fetchurl {
    url = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
    sha256 = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";
  };
  chat = fetchurl {
    url = "https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/main/SmolLM2-135M-Instruct-Q8_0.gguf";
    sha256 = "5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83";
  };
  vad = fetchurl {
    url = "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";
    sha256 = "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf";
  };
  # Qwen3-ASR and its audio part, at the commit the app pins them to (about 1 GB)
  asr = fetchurl {
    url = "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/Qwen3-ASR-0.6B-Q8_0.gguf";
    sha256 = "05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d";
  };
  asrProjector = fetchurl {
    url = "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf";
    sha256 = "3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d";
  };
  # Photos' selecting: Meta's SAM 2.1 (tiny), as Meta gives it out (core/ai/engine/src/sam.rs)
  sam = fetchurl {
    url = "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_tiny.pt";
    sha256 = "7402e0d864fa82708a20fbd15bc84245c2f26dff0eb43a4b5b93452deb34be69";
  };
  # and one of its larger sizes: the same code runs them all
  sam-base = fetchurl {
    url = "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_base_plus.pt";
    sha256 = "a2345aede8715ab1d5d31b4a509fb160c5a4af1970f199d9054ccfb746c004c5";
  };
  # networks that look at a picture, each its maker's own ONNX file
  faceFinder = fetchurl {
    url = "https://huggingface.co/metrika-labs/FaceDetector-medium/resolve/c5daea0ecaa32d8234011081983b379c7d7a17dd/model.onnx";
    sha256 = "e889c2c549dd275d81243a82b505db3ed4240ec3f2f3b1eb46eb847dcf3c3bdd";
  };
  facePoints = fetchurl {
    url = "https://huggingface.co/naklitechie/face-landmarks-onnx/resolve/575c33816c840c5b156398adb485e4f8d138adc2/face_landmarks.onnx";
    sha256 = "f38c3321ceffbc9e95103480ad38cc3f52e7e1bde2bcee7cd9355d0b9138ac0c";
  };
  sface = fetchurl {
    url = "https://huggingface.co/opencv/face_recognition_sface/resolve/3d7082438a6e4551e840c9b2bb60b71e8da4b524/face_recognition_sface_2021dec.onnx";
    sha256 = "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79";
  };
  auraface = fetchurl {
    url = "https://huggingface.co/fal/AuraFace-v1/resolve/af6d057c9b0ec4071d4c49c80e3539258798b609/glintr100.onnx";
    sha256 = "a7933ea5330113b01c9b60351d8f4c33003f145d8470ac5f0e52ee2effe25c60";
  };
  # PP-OCRv6 small, which reads text in pictures: what finds lines, what reads one, and the characters (Apache-2.0)
  textFinds = fetchurl {
    url = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx";
    sha256 = "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e";
  };
  textReads = fetchurl {
    url = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx";
    sha256 = "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634";
  };
  # the characters it knows
  textLetters = fetchurl {
    url = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml";
    sha256 = "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1";
  };
  # and Google's OWLv2 (base), which finds what words name, with its list of pieces (core/ai/engine/src/owl.rs)
  owl = fetchurl {
    url = "https://huggingface.co/google/owlv2-base-patch16-ensemble/resolve/cfd3195ba4ea9592eec887ded089f4c08eff231d/model.safetensors";
    sha256 = "e1e130b9e404cf91a75ad45644c1da9d7fa5284085eecc864266a6923efb99e7";
  };
  owlPieces = fetchurl {
    url = "https://huggingface.co/google/owlv2-base-patch16-ensemble/resolve/cfd3195ba4ea9592eec887ded089f4c08eff231d/merges.txt";
    sha256 = "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a";
  };
}
