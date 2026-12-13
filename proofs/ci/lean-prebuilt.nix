# Import a verified Lean distribution as an immutable input, then relocate its
# ELF loader/library dependencies into the Nix closure. No host /lib is mounted.
{ pkgs, distribution }:
pkgs.stdenvNoCC.mkDerivation {
  name = "commonty-lean-4.36.0";
  src = distribution;
  nativeBuildInputs = [ pkgs.autoPatchelfHook ];
  buildInputs = [
    pkgs.stdenv.cc.cc.lib
    pkgs.zlib
    pkgs.gmp
  ];
  dontStrip = true;
  dontConfigure = true;
  dontBuild = true;
  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
