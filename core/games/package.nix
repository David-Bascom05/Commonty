{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
  # the runner inside a game server's VM, instead of the rules
  runner ? false,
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
    lib.getAttrs [ "commonty-games-core" "commonty-games-box" "commonty-games-mods" "commonty-games-runner" ]
      (rust.workspace {
        commonty-games-core = crate ./core [ ./core/tests ];
        commonty-games-box = crate ./box [ ./box/tests ];
        commonty-games-mods = crate ./mods [ ./mods/tests ];
        commonty-games-runner = crate ./runner [ ./runner/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-games-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else if runner then
  members.commonty-games-runner.build
else
  members.commonty-games-core.build
