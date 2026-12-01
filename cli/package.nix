{
  lib,
  rustPlatform,
  makeWrapper,
  age,
  curl,
  git,
  nixos-anywhere,
  openssh,
  # what a box carries: the agent alone, without the admin's tools
  agentOnly ? false,
}:
rustPlatform.buildRustPackage {
  pname = "commonty";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  cargoBuildFlags = lib.optionals agentOnly [
    "--bin"
    "commonty-agent"
  ];
  nativeBuildInputs = [ makeWrapper ];
  postInstall = lib.optionalString (!agentOnly) ''
    wrapProgram $out/bin/commonty --prefix PATH : ${
      lib.makeBinPath [
        age
        curl
        git
        nixos-anywhere
        openssh
      ]
    }
  '';
  meta.mainProgram = if agentOnly then "commonty-agent" else "commonty";
}
