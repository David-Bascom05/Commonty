{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "commonty-ci-source-guard";
  version = "0.1.0";
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;
}
