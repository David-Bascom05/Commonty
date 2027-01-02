{
  lib,
  pkgs,
  # the check runs every test of the crates; the package alone skips them
  runTests ? false,
  # the services a box runs (os/services/ai)
  box ? false,
}:
# The shared runtime, the ggml engine that Dictation, AI and Monty use, models
# on this device, chat, and Dictation's core (docs/design/dictation.md, Tests)
let
  rust = import ../rust.nix { inherit pkgs lib; };
  models = import ./models.nix { inherit (pkgs) fetchurl; };
  members = (rust.workspace { }).workspaceMembers;
  engineTests.postUnpack = "mkdir -p engine faces && cp -r ${./engine/tests} engine/tests && cp -r --no-preserve=mode ${./faces/tests} faces/";
  # the engine's test models, by hash
  tested =
    m:
    ((rust.tested m).override (old: {
      crateOverrides = old.crateOverrides // {
        # their tests share the engine's test models
        commonty-ai-device = attrs: old.crateOverrides.commonty-ai-device attrs // engineTests;
        commonty-ai-faces = attrs: (old.crateOverrides.commonty-ai-faces or (_: { })) attrs // engineTests;
        commonty-ai-box = attrs: (old.crateOverrides.commonty-ai-box or (_: { })) attrs // engineTests;
      };
    })).test.overrideAttrs (old: {
      COMMONTY_TEST_CHAT_MODEL = models.chat;
      COMMONTY_TEST_WHISPER_MODEL = models.whisper;
      COMMONTY_TEST_VAD_MODEL = models.vad;
      COMMONTY_TEST_SAM_MODEL = models.sam;
      COMMONTY_TEST_SAM_BASE_MODEL = models.sam-base;
      COMMONTY_TEST_OWL_MODEL = models.owl;
      COMMONTY_TEST_OWL_PIECES = models.owlPieces;
      COMMONTY_TEST_ASR_MODEL = models.asr;
      COMMONTY_TEST_ASR_PROJECTOR = models.asrProjector;
      COMMONTY_TEST_TEXT_FINDS = models.textFinds;
      COMMONTY_TEST_TEXT_READS = models.textReads;
      COMMONTY_TEST_TEXT_LETTERS = models.textLetters;
      COMMONTY_TEST_FACE_FINDER = models.faceFinder;
      COMMONTY_TEST_FACE_POINTS = models.facePoints;
      COMMONTY_TEST_SFACE = models.sface;
      COMMONTY_TEST_AURAFACE = models.auraface;
      COMMONTY_TEST_TEXT_FINDS = models.textFinds;
      COMMONTY_TEST_TEXT_READS = models.textReads;
      COMMONTY_TEST_TEXT_LETTERS = models.textLetters;
    });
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
if box then
  members.commonty-ai-box.build
  // {
    meta = (members.commonty-ai-box.build.meta or { }) // {
      mainProgram = "commonty-ai-box";
    };
  }
else if !runTests then
  members.commonty-ai.build
else
pkgs.linkFarm "commonty-ai-tests" [
  { name = "engine-vendor"; path = vendorIsUpstream; }
  { name = "runtime"; path = tested members.commonty-ai-runtime; }
  { name = "ai"; path = tested members.commonty-ai; }
  { name = "engine"; path = tested members.commonty-ai-engine; }
  { name = "faces"; path = tested members.commonty-ai-faces; }
  { name = "reading"; path = tested members.commonty-ai-reading; }
  { name = "device"; path = tested members.commonty-ai-device; }
  { name = "box"; path = tested members.commonty-ai-box; }
  { name = "voice"; path = tested members.commonty-voice; }
  { name = "voice-mic"; path = tested members.commonty-voice-mic; }
  { name = "voice-run"; path = tested members.commonty-voice-run; }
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
        testPreRun = old.testPreRun + "\nexport LD_LIBRARY_PATH=${lib.makeLibraryPath [ pkgs.libx11 pkgs.libxi pkgs.libxtst ]}";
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
]
