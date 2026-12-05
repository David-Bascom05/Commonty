{
  lib,
  pkgs,
  git,
  # the check runs every test of every crate; the package alone skips them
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
    lib.getAttrs [ "commonty-git-core" "commonty-git" ]
      (rust.workspace {
        commonty-git-core = crate ./core [ ./core/tests ];
        commonty-git = crate ./remote [ ./remote/tests ];
      }).workspaceMembers;
  device = members.commonty-git.build;
in
if runTests then
  pkgs.linkFarm "commonty-git-tests" [
    {
      name = "commonty-git-core";
      path = (rust.tested members.commonty-git-core).test;
    }
    {
      # the end-to-end test drives stock git, which runs the helper from PATH
      name = "commonty-git";
      path =
        ((rust.tested members.commonty-git).override {
          testInputs = [
            git
            device
          ];
        }).test;
    }
  ]
else
  pkgs.symlinkJoin {
    name = "commonty-git";
    paths = [ device ];
    meta.mainProgram = "commonty-git";
  }
