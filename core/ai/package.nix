{
  lib,
  pkgs,
  # the check runs every test of the crates; the package alone skips them
  runTests ? false,
}:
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
    lib.getAttrs [ "commonty-ai-runtime" "commonty-ai" "commonty-ai-box" "commonty-ai-agent" "commonty-sdk" ]
      (rust.workspace {
        commonty-ai-runtime = crate ./runtime [ ];
        commonty-ai = crate ./core [ ];
        commonty-ai-box = crate ./box [ ];
        commonty-ai-agent = crate ./agent [ ];
        commonty-sdk = crate ./sdk/rust [ ];
      }).workspaceMembers;
  # the pinned llama.cpp server: its --help is held to the flags the
  # runtime was written against (llama.rs)
  tested =
    m:
    (rust.tested m).test.overrideAttrs (old: {
      COMMONTY_LLAMA_SERVER = "${pkgs.llama-cpp}/bin/llama-server";
    });
in
if runTests then
  pkgs.linkFarm "commonty-ai-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = tested m;
    }) members
  )
else
  members.commonty-ai.build
