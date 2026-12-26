# A Worker as Cloudflare runs it. crate2nix builds natively only, so this goes
# through cargo with the locked crates vendored from the root Cargo.lock
# (nothing fetched at build time), and worker-build makes the wasm and its
# JavaScript shim. The outside crates are compiled first and by themselves
# (`outside`): only the lock or a manifest changes them, and main keeps them
# for every run (.github/nix-crates.py)
{
  source,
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
let
  build =
    more:
    stdenv.mkDerivation (
      {
        version = "0.1.0";
        cargoDeps = rustPlatform.importCargoLock { lockFileContents = source.lock; };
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
      }
      // more
    );
  # our crates are empty here, and none of what they compile to is taken along:
  # Cargo tells a changed file by its time, which is the same all over a store
  outside = build {
    pname = "${source.member}-outside";
    src = source.outside;
    buildPhase = ''
      runHook preBuild
      export HOME=$TMPDIR
      (cd ${source.folder} && worker-build --profile worker) || echo "an empty Worker has no wasm to bind"
      # cargo itself went through
      [ -e target/wasm32-unknown-unknown/worker/${builtins.replaceStrings [ "-" ] [ "_" ] source.member}.wasm ]
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      mkdir $out
      tar -C target --exclude='*commonty*' -cf - . | tar -C $out -xf -
      runHook postInstall
    '';
    dontFixup = true;
  };
in
build {
  pname = "${source.member}-wasm";
  inherit (source) src;
  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR
    cp -r --preserve=timestamps ${outside} target
    chmod -R u+w target
    cd ${source.folder}
    worker-build --profile worker
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    cp -r build $out
    runHook postInstall
  '';
}
