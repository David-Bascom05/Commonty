{
  lib,
  rustPlatform,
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
  '';
  meta.mainProgram = if agentOnly then "commonty-agent" else "commonty";
}
