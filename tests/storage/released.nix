# The released storage programs beside this tree's (released.py). The release
# is pinned by hash: its storage package as its boxes run it, from the release's
# own binary cache. Bump it with each release. An x86_64 release, so x86_64 only.
{ pkgs }:
let
  released = pkgs.stdenv.mkDerivation {
    name = "commonty-storage-released-0.46";
    src = pkgs.fetchurl {
      url = "https://github.com/David-Bascom05/Commonty/releases/download/v0.46/sha256-1n7034g2kc200lvp715z9xsvwkg4mxsra2jds6s4d4ai827mxhvq.nar.zst";
      sha256 = "c93216bdeedc55b6616dcaaee65fb66fa1d4b2b740693b25357c1c60869096f0";
    };
    nativeBuildInputs = [
      pkgs.zstd
      pkgs.nix
      pkgs.autoPatchelfHook
    ];
    buildInputs = [ pkgs.stdenv.cc.cc.lib ];
    dontUnpack = true;
    dontStrip = true;
    installPhase = ''
      export NIX_STATE_DIR=$TMPDIR/nix
      zstd -dc $src | nix-store --restore $out
    '';
  };
  this = pkgs.callPackage ../../core/storage/package.nix { };
in
pkgs.runCommand "storage-released"
  {
    nativeBuildInputs = [
      pkgs.python3
      pkgs.openssl
    ];
  }
  ''
    python3 -I ${./released.py} ${released}/bin ${this}/bin | tee $out
    test "''${PIPESTATUS[0]}" = 0
  ''
