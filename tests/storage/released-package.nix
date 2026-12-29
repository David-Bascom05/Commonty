# The released storage programs as its boxes run them, from the release's own
# binary cache, pinned by hash: never compiled here. Moved by
# .github/release/released.py.
# An x86_64 release, so x86_64 only.
{ pkgs }:
pkgs.stdenv.mkDerivation {
  name = "commonty-storage-released-0.48";
  src = pkgs.fetchurl {
    url = "https://github.com/David-Bascom05/Commonty/releases/download/v0.48/sha256-1c6p4mskl4dxfljswm2zrgrilla1w4hnks90mswyrwd5lpxya1j5.nar.zst";
    sha256 = "44a54dcc98ea2bb1276d891cd041fc3d11d39ce070aab5fab7eef05b841006ff";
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
