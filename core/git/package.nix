{
  lib,
  pkgs,
  git,
  # the check runs every test of every crate; the package alone skips them
  runTests ? false,
  # the box's service instead of the device's tools
  forBox ? false,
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
    lib.getAttrs
      [
        "commonty-git-core"
        "commonty-git"
        "commonty-git-view"
        "commonty-git-box"
      ]
      (rust.workspace {
        commonty-git-core = crate ./core [ ./core/tests ];
        commonty-git = crate ./remote [ ./remote/tests ];
        commonty-git-view = crate ./view [ ./view/tests ];
        commonty-git-box = crate ./box [ ./box/tests ];
      }).workspaceMembers;
  device = members.commonty-git.build;
  box = members.commonty-git-box.build;
  # tests that drive stock git, which runs the helper from PATH
  withGit =
    m: inputs:
    ((rust.tested m).override {
      testInputs = [ git ] ++ inputs;
    }).test;
in
if runTests then
  pkgs.linkFarm "commonty-git-tests" [
    {
      name = "commonty-git-core";
      path = (rust.tested members.commonty-git-core).test;
    }
    {
      name = "commonty-git";
      path = withGit members.commonty-git [ device ];
    }
    {
      name = "commonty-git-view";
      path = withGit members.commonty-git-view [ ];
    }
    {
      name = "commonty-git-box";
      path = withGit members.commonty-git-box [ device ];
    }
  ]
else if forBox then
  pkgs.symlinkJoin {
    name = "commonty-git-box";
    paths = [ box ];
    nativeBuildInputs = [ pkgs.makeWrapper ];
    # git does the serving: http-backend, index-pack, update-ref
    postBuild = ''
      wrapProgram $out/bin/commonty-git-box --prefix PATH : ${lib.makeBinPath [ git ]}
    '';
    meta.mainProgram = "commonty-git-box";
  }
else
  pkgs.symlinkJoin {
    name = "commonty-git";
    paths = [ device ];
    meta.mainProgram = "commonty-git";
  }
