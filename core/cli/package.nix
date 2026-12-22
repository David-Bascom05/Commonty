{
  lib,
  pkgs,
  runCommand,
  makeWrapper,
  age,
  age-plugin-tpm,
  cloudflared,
  curl,
  gh,
  git,
  iproute2,
  libisoburn,
  nixos-anywhere,
  openssh,
  sops,
  util-linux,
  zstd,
  # what a box carries: the agent alone, without the admin's tools
  agentOnly ? false,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crates = rust.workspace {
    commonty = lib.fileset.toSource {
      root = ./.;
      fileset = lib.fileset.unions [
        ./Cargo.toml
        ./src
        ./tests
      ];
    };
  };
  member = crates.workspaceMembers.commonty;
  build = member.build;
in
# the check: the unit tests' log
if runTests then
  # the release tests sign and check with ssh-keygen, and download with curl
  ((rust.tested member).override {
    testInputs = [
      curl
      openssh
    ];
  }).test
else if agentOnly then
  # copied, so a box's closure holds the agent and not the admin's tool
  runCommand "commonty-agent-0.1.0" { meta.mainProgram = "commonty-agent"; } ''
    install -Dm755 ${build}/bin/commonty-agent $out/bin/commonty-agent
  ''
else
  runCommand "commonty-0.1.0"
    {
      nativeBuildInputs = [ makeWrapper ];
      meta.mainProgram = "commonty";
    }
    ''
      mkdir -p $out/bin
      install -m755 ${build}/bin/commonty-agent $out/bin/
      makeWrapper ${build}/bin/commonty $out/bin/commonty --prefix PATH : ${
        lib.makeBinPath [
          age
          age-plugin-tpm
          cloudflared
          curl
          gh
          git
          iproute2
          libisoburn
          nixos-anywhere
          openssh
          sops
          util-linux
          zstd
        ]
      }
    ''
