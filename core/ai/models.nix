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
