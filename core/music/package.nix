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
    lib.getAttrs [ "commonty-music-core" "commonty-music-play" "commonty-music-store" "commonty-music-subsonic" "commonty-music-cast" ]
      (rust.workspace {
        commonty-music-core = crate ./core [ ./core/tests ];
        commonty-music-play = crate ./play [ ./play/tests ];
        commonty-music-store = crate ./store [ ./store/tests ];
        commonty-music-subsonic = crate ./subsonic [ ./subsonic/tests ];
        commonty-music-cast = crate ./cast [ ./cast/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-music-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-music-core.build
