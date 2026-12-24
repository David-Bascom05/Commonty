{
  lib,
  pkgs,
  git,
  # stock git-lfs, which the large-file tests drive through git-lfs-commonty
  git-lfs,
  # the check runs every test of every crate; the package alone skips them
  runTests ? false,
  # the box's service instead of the device's tools
  forBox ? false,
  # with the test agent, for the tests that drive stock git from outside
  # Rust; never in a package for members
  testing ? false,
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
        "commonty-git-monty"
        "commonty-git-testing"
        "commonty-git-keys"
        "commonty-agent"
      ]
      (rust.workspace {
        commonty-git-core = crate ./core [ ./core/tests ];
        commonty-git = crate ./remote [ ./remote/tests ];
        commonty-git-testing = crate ./testing [ ./testing/tests ];
        commonty-git-keys = crate ./keys [ ./keys/tests ];
        commonty-accounts-limited = crate ../accounts/limited [ ];
        commonty-accounts-core = crate ../accounts/core [ ];
        commonty-agent = crate ../../app/agent [ ];
        commonty-git-view = crate ./view [ ./view/tests ];
        commonty-git-box = crate ./box [ ./box/tests ];
        commonty-git-monty = crate ./monty [ ./monty/tests ];
        commonty-monty-api = crate ../monty/api [ ../monty/api/tests ];
      }).workspaceMembers;
  device = members.commonty-git.build;
  # tests only: an agent for devices whose keys are in files
  testAgent = members.commonty-git-testing.build;
  # the member's command, for the VM test (the app ships its own copy)
  cli = members.commonty-agent.build;
  box = members.commonty-git-box.build;
  # tests that drive stock git and git-lfs, which run the helper and the
  # transfer agent from PATH
  withGit =
    m: inputs:
    ((rust.tested m).override {
      testInputs = [
        git
        git-lfs
      ]
      ++ inputs;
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
      path = withGit members.commonty-git [ ];
    }
    {
      # stock git through the helper, each device answered by its own test
      # agent (testing/, never in a build for members)
      name = "commonty-git-testing";
      path = withGit members.commonty-git-testing [ device ];
    }
    {
      # stock git over HTTP with a limited key (keys/, the app serves it)
      name = "commonty-git-keys";
      path = withGit members.commonty-git-keys [ ];
    }
    {
      # the agent's requests, frames, socket, program choice, limits, install
      name = "commonty-agent";
      path = (rust.tested members.commonty-agent).test;
    }
    {
      name = "commonty-git-view";
      path = withGit members.commonty-git-view [ ];
    }
    {
      # what Git publishes to Monty: manifest, state, index, contract tests
      name = "commonty-git-monty";
      path = (rust.tested members.commonty-git-monty).test;
    }
    {
      name = "commonty-git-box";
      # with stock npm, pip, cargo and skopeo, which read the box's
      # registries (packages.rs)
      path = withGit members.commonty-git-box [
        device
        pkgs.nodejs
        (pkgs.python3.withPackages (p: [ p.pip ]))
        pkgs.cargo
        pkgs.rustc
        pkgs.skopeo
      ];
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
  # git-remote-commonty and git-lfs-commonty (git-lfs's transfer agent),
  # which reach the Commonty app; git and git-lfs come from the device. With
  # them commonty-cli, the member's `commonty`; with `testing`, for the tests
  # that drive stock git from outside Rust (the VM test, the app's walk),
  # commonty-test-agent, which answers for a device whose keys are in files
  pkgs.symlinkJoin {
    name = "commonty-git";
    paths = [
      device
      cli
    ]
    ++ lib.optional testing testAgent;
    meta.mainProgram = "git-remote-commonty";
  }
