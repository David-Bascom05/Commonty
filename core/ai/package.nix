{
  lib,
  pkgs,
  # the check runs every test of the crates; the package alone skips them
  runTests ? false,
  # the services a box runs (os/services/ai)
  box ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  models = import ./models.nix { inherit (pkgs) fetchurl; };
  members = lib.getAttrs [
    "commonty-ai-runtime"
    "commonty-ai"
    # the ggml engine Dictation and chat share, and models on this device
    "commonty-ai-engine"
    "commonty-ai-device"
    "commonty-ai-box"
  ] (rust.workspace { }).workspaceMembers;
  engineTests.postUnpack = "mkdir -p engine && cp -r ${./engine/tests} engine/tests";
  # the engine's small test models, by hash
  tested =
    m:
    ((rust.tested m).override (old: {
      crateOverrides = old.crateOverrides // {
        # their tests share the engine's test models
        commonty-ai-device = attrs: old.crateOverrides.commonty-ai-device attrs // engineTests;
        commonty-ai-box = attrs: (old.crateOverrides.commonty-ai-box or (_: { })) attrs // engineTests;
      };
    })).test.overrideAttrs (old: {
      COMMONTY_TEST_CHAT_MODEL = models.chat;
      COMMONTY_TEST_WHISPER_MODEL = models.whisper;
      COMMONTY_TEST_VAD_MODEL = models.vad;
    });
in
if runTests then
  pkgs.linkFarm "commonty-ai-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = tested m;
    }) members
  )
else if box then
  members.commonty-ai-box.build
  // {
    meta = (members.commonty-ai-box.build.meta or { }) // {
      mainProgram = "commonty-ai-box";
    };
  }
else
  members.commonty-ai.build
