# Commonty for a NAS (docs/design/nas.md): its tests, or the image a person
# loads by hand, one file for each kind of processor. In the image: the one
# program, linked with all it needs, and the folder it keeps its state in
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member = (rust.workspace { }).workspaceMembers.commonty-nas;
  upstream = import ../rust-project.nix { inherit pkgs; } {
    name = "rust-nas";
    targets = [
      "aarch64-unknown-linux-musl"
      "x86_64-unknown-linux-musl"
    ];
  };
  alone = rust.alone "commonty-nas";
  program =
    cpu:
    let
      target = "${cpu}-unknown-linux-musl";
      under = builtins.replaceStrings [ "-" ] [ "_" ] target;
    in
    pkgs.stdenv.mkDerivation {
      pname = "commonty-nas-${cpu}";
      version = "1";
      inherit (alone) src;
      cargoDeps = pkgs.rustPlatform.importCargoLock { lockFileContents = alone.lock; };
      nativeBuildInputs = [
        upstream
        pkgs.rustPlatform.cargoSetupHook
        pkgs.zig
      ];
      dontUseZigBuild = true;
      dontUseZigConfigure = true;
      dontUseZigCheck = true;
      dontUseZigInstall = true;
      # the few C parts with zig, which has musl for both; Rust links alone
      buildPhase = ''
        runHook preBuild
        export HOME=$TMPDIR ZIG_GLOBAL_CACHE_DIR=$TMPDIR/zig ZIG_LOCAL_CACHE_DIR=$TMPDIR/zig
        cat > cc <<'END'
        #!${pkgs.runtimeShell}
        # zig names the target its own way
        for a; do shift; case $a in --target=*|-target=*) ;; *) set -- "$@" "$a" ;; esac; done
        exec zig cc -target ${cpu}-linux-musl "$@"
        END
        printf '#!${pkgs.runtimeShell}\nexec zig ar "$@"\n' > ar
        chmod +x cc ar
        export CC_${under}=$PWD/cc AR_${under}=$PWD/ar
        # nixpkgs strips only this machine's kind
        export CARGO_PROFILE_RELEASE_STRIP=symbols
        export CARGO_TARGET_${lib.toUpper under}_LINKER=rust-lld
        export RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes -Ctarget-feature=+crt-static --remap-path-prefix=$NIX_BUILD_TOP=/build"
        cargo build --offline --release --target ${target} -p commonty-nas --bin commonty-nas
        runHook postBuild
      '';
      installPhase = ''
        install -Dm755 target/${target}/release/commonty-nas $out/bin/commonty-nas
      '';
      disallowedReferences = [ upstream ];
    };
  image =
    { cpu, name }:
    pkgs.dockerTools.buildImage {
      # src/compose.rs names it
      name = "commonty-nas";
      tag = "1";
      architecture = name;
      extraCommands = ''
        install -Dm755 ${program cpu}/bin/commonty-nas commonty-nas
        # whoever the person runs it as keeps its state there: a new volume
        # takes this folder's rights
        mkdir -m 1777 data
        mkdir -m 755 folders
      '';
      config = {
        Entrypoint = [ "/commonty-nas" ];
        User = "65534:65534";
        Volumes."/data" = { };
      };
    };
in
if runTests then
  (rust.tested member).test
else
  pkgs.runCommand "commonty-nas-images" { } ''
    mkdir $out
    cp ${image { cpu = "x86_64"; name = "amd64"; }} $out/commonty-nas-x86_64.tar.gz
    cp ${image { cpu = "aarch64"; name = "arm64"; }} $out/commonty-nas-arm64.tar.gz
  ''
