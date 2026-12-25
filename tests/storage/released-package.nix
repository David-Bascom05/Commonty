# The released storage programs as its boxes run them, from the release's own
# binary cache, pinned by hash: never compiled here. Bump it with each release.
# An x86_64 release, so x86_64 only.
{ pkgs }:
pkgs.stdenv.mkDerivation {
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
}
