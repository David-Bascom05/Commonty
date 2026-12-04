# The names Worker as Cloudflare runs it. crate2nix builds natively only, so
# this one build goes through cargo with the locked crates vendored from the
# root Cargo.lock (nothing fetched at build time), and worker-build makes the
# wasm and its JavaScript shim. Tests stay in package.nix.
{
  lib,
  pkgs,
  stdenv,
  rustPlatform,
  cargo,
  rustc,
  lld,
  worker-build,
  wasm-bindgen-cli_0_2_121,
  esbuild,
  binaryen,
}:
stdenv.mkDerivation {
  pname = "commonty-accounts-worker-wasm";
  version = "0.1.0";
  # Cargo loads the whole workspace, so every member's manifest and sources
  src = (import ../rust.nix { inherit pkgs lib; }).cargoSource [ ];
  cargoDeps = rustPlatform.importCargoLock { lockFile = ../../Cargo.lock; };
  nativeBuildInputs = [
    rustPlatform.cargoSetupHook
    cargo
    rustc
    lld
    worker-build
    wasm-bindgen-cli_0_2_121
    esbuild
    binaryen
  ];
  env = {
    CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER = "wasm-ld";
    WASM_BINDGEN_BIN = "wasm-bindgen";
    ESBUILD_BIN = "esbuild";
    WASM_OPT_BIN = "wasm-opt";
  };
  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR
    cd core/accounts/worker
    worker-build --profile release-worker
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    cp -r build $out
    runHook postInstall
  '';
}
