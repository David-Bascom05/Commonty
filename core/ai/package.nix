{
  lib,
  pkgs,
}:
# The shared runtime, Dictation's core and the ggml engine, each crate with
# its unit and integration tests run (docs/design/dictation.md, Tests). The
# engine builds whisper.cpp from the vendored source with CMake; its test
# model is the pinned file, fetched by hash (the sandbox has no network).
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate =
    dir: extra:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions (
        [
          (dir + "/Cargo.toml")
          (dir + "/src")
        ]
        ++ extra
      );
    };
  members =
    lib.getAttrs [ "commonty-ai-runtime" "commonty-voice" "commonty-ai-engine" "commonty-voice-mic" "commonty-voice-run" "commonty-voice-typex" "commonty-voice-portal" "commonty-voice-typewin" "commonty-voice-typemac" ]
      (rust.workspace {
        commonty-ai-runtime = crate ./runtime [ ];
        commonty-voice = crate ../voice [ ];
        commonty-voice-mic = crate ../voice/mic [ ];
        commonty-voice-typewin = crate ../voice/typewin [ ];
        commonty-voice-typemac = crate ../voice/typemac [ ];
        commonty-voice-portal = crate ../voice/portal [ ../voice/portal/tests ];
        commonty-voice-typex = crate ../voice/typex [ ../voice/typex/tests ];
        commonty-voice-run = crate ../voice/run [ ../voice/run/tests ];
        commonty-ai-engine = crate ./engine [
          ./engine/build.rs
          ./engine/native
          ./engine/vendor
          ./engine/tests
        ];
      }).workspaceMembers;
  model = pkgs.fetchurl {
    url = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
    sha256 = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";
  };
  chatModel = pkgs.fetchurl {
    url = "https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/main/SmolLM2-135M-Instruct-Q8_0.gguf";
    sha256 = "5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83";
  };
  vadModel = pkgs.fetchurl {
    url = "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";
    sha256 = "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf";
  };
  # Qwen3-ASR and its audio part, at the commit the app pins them to (about 1 GB: the speech model's tests need them)
  asrModel = pkgs.fetchurl {
    url = "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/Qwen3-ASR-0.6B-Q8_0.gguf";
    sha256 = "05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d";
  };
  asrProjector = pkgs.fetchurl {
    url = "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf";
    sha256 = "3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d";
  };
  tested = m: ((rust.tested m).override (old: {
    testPreRun = old.testPreRun + "\nexport COMMONTY_TEST_WHISPER_MODEL=${model}\nexport COMMONTY_TEST_CHAT_MODEL=${chatModel}\nexport COMMONTY_TEST_VAD_MODEL=${vadModel}\nexport COMMONTY_TEST_ASR_MODEL=${asrModel}\nexport COMMONTY_TEST_ASR_PROJECTOR=${asrProjector}";
  })).test;
  # engine/vendor is what upstream's two commits and our patches make, and no file of it was changed by hand
  upstream = name: hash: let v = lib.head (lib.filter (u: u.name == name) vendored); in pkgs.fetchzip {
    url = "${v.url}/archive/${v.commit}.tar.gz";
    inherit hash;
  };
  # the commits, as vendor.py wrote them on top of vendor/FILES: `# <name>: <address> <tag> <commit>, licence ...`
  vendored = lib.concatMap (l: let m = builtins.match "# ([^ :]+): ([^ ]+) [^ ]+ ([0-9a-f]{40}), .*" l; in lib.optional (m != null) {
    name = lib.elemAt m 0;
    url = lib.elemAt m 1;
    commit = lib.elemAt m 2;
  }) (lib.splitString "\n" (builtins.readFile ./engine/vendor/FILES));
  vendorIsUpstream = pkgs.runCommand "commonty-ai-engine-vendor" { nativeBuildInputs = [ pkgs.python3 pkgs.patch ]; } ''
    mkdir from
    ln -s ${upstream "llama.cpp" "sha256-X3IOGpbYJ682ZG6ImlC7d3kHhc2KkfVf31ezZh7M0T8="} from/llama.cpp
    ln -s ${upstream "whisper.cpp" "sha256-FAlGoCPE/Y9nB16GSNAYjAN6ddvgQMk6siiUFRzAx2I="} from/whisper.cpp
    python3 ${lib.fileset.toSource {
      root = ./engine;
      fileset = lib.fileset.unions [ ./engine/vendor.py ./engine/patches ./engine/vendor ];
    }}/vendor.py --same --from "$PWD/from"
    touch $out
  '';
in
pkgs.linkFarm "commonty-ai-tests" [
  { name = "engine-vendor"; path = vendorIsUpstream; }
  { name = "runtime"; path = (rust.tested members.commonty-ai-runtime).test; }
  { name = "voice"; path = (rust.tested members.commonty-voice).test; }
  { name = "voice-mic"; path = (rust.tested members.commonty-voice-mic).test; }
  # typing into a real X11 window: a private Xvfb, xev, and the X libraries found at run time
  {
    name = "voice-typex";
    path =
      ((rust.tested members.commonty-voice-typex).override (old: {
        testInputs = [
          pkgs.xvfb
          pkgs.xev
          pkgs.xeyes
          # xev writes by lines when run under it (it writes in blocks to a pipe otherwise)
          pkgs.coreutils
        ];
        testPreRun = old.testPreRun + "\nexport LD_LIBRARY_PATH=${lib.makeLibraryPath [ pkgs.libx11 pkgs.libxtst ]}";
      })).test;
  }
  # no tests of their own run here: the Windows and macOS layers are built for their systems; on Linux they are empty
  { name = "voice-typewin"; path = members.commonty-voice-typewin.build; }
  { name = "voice-typemac"; path = members.commonty-voice-typemac.build; }
  # the portals against a stand-in desktop on a private D-Bus daemon
  {
    name = "voice-portal";
    path =
      ((rust.tested members.commonty-voice-portal).override (old: {
        testInputs = [ pkgs.dbus ];
      })).test;
  }
  { name = "voice-run"; path = tested members.commonty-voice-run; }
  { name = "engine"; path = tested members.commonty-ai-engine; }
]
