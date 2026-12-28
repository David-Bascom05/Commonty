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
}
