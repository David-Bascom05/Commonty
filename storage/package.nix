{
  lib,
  rustPlatform,
  # the check runs every test of both crates; the package alone skips them
  runTests ? false,
}:
rustPlatform.buildRustPackage {
  pname = "commonty-storage";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./core/Cargo.toml
      ./core/src
      ./core/tests
      ./store/Cargo.toml
      ./store/src
      ./store/tests
      ./store/benches
      ./net/Cargo.toml
      ./net/src
      ./net/tests
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  cargoBuildFlags = [
    "--package"
    "commonty-storage-net"
  ];
  doCheck = runTests;
  cargoTestFlags = [ "--workspace" ];
  meta.mainProgram = "commonty-storage";
}
