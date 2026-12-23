{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
  # the converter service a box runs (os/services/movies)
  converter ? false,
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
    lib.getAttrs [ "commonty-movies-core" "commonty-movies-monty" "commonty-movies-store" "commonty-movies-convert" ]
      (rust.workspace {
        commonty-movies-core = crate ./core [ ./core/tests ];
        commonty-movies-monty = crate ./monty [ ./monty/tests ];
        commonty-movies-store = crate ./store [ ./store/tests ];
        commonty-movies-convert = crate ./convert [ ./convert/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-movies-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      # the converter's tests drive a real ffmpeg (tests/convert.rs)
      path =
        if name == "commonty-movies-convert" then
          ((rust.tested m).override { testInputs = [ pkgs.ffmpeg-headless ]; }).test
        else
          (rust.tested m).test;
    }) members
  )
else if converter then
  members.commonty-movies-convert.build
  // {
    meta = (members.commonty-movies-convert.build.meta or { }) // {
      mainProgram = "commonty-movies-convert";
    };
  }
else
  members.commonty-movies-core.build
