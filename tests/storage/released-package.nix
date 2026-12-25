# The released storage programs as its boxes run them, from the release's own
# binary cache, pinned by hash: never compiled here. Bump it with each release.
# An x86_64 release, so x86_64 only.
{ pkgs }:
pkgs.stdenv.mkDerivation {
  name = "commonty-storage-released-0.47";
  src = pkgs.fetchurl {
    url = "https://github.com/David-Bascom05/Commonty/releases/download/v0.47/sha256-0h9635nk834071q6kwazg4dsy46slvsbpv9sngll55m686bfh6lw.nar.zst";
    sha256 = "3f3a3aeeff38c2dec7a4eaca725ae8fc5073db08eedd1eb01539cf585459e66f";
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
