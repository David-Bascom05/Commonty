# The one Rust of rust-toolchain.toml, as the Rust project ships it, for what
# nixpkgs' older rustc can't build: ForgeCAD goes through a boxed array as
# only a newer one can. Once nixpkgs' rustc is as new, this file can go.
# A raised rust-toolchain.toml needs its hashes here
{
  lib,
  stdenv,
  fetchurl,
  autoPatchelfHook,
  zlib,
  makeRustPlatform,
}:
let
  version = (lib.importTOML ../../rust-toolchain.toml).toolchain.channel;
  hashes = {
    x86_64-linux = {
      rustc = "sha256-5LAVy9LMir1Eq3npf4E+n2BTBp7xyzCTgp0vJeGmuu0=";
      cargo = "sha256-PjRdJ3NtP9hNoSX22QI8STvOqjqKbVAHyzmIoo+8og4=";
      rust-std = "sha256-YRTfkkWbASFEps3v13eVSTRKEVyxRdVVQaUcuncZs7Q=";
    };
    aarch64-linux = {
      rustc = "sha256-rMwZGnFyNQteFJOPNGnlbqvWG+B2M1RtvX2BkdImoWo=";
      cargo = "sha256-T8/q330b8HWlP8NPKqm77LjjHrZ7lHAyOLfHTOZYPdg=";
      rust-std = "sha256-2rbC6tCEB6TCqysok5gRyqMNUtURnvUU84y+9iF0iSY=";
    };
  };
  rust = stdenv.mkDerivation {
    pname = "rust";
    inherit version;
    srcs = lib.mapAttrsToList (
      name: hash:
      fetchurl {
        url = "https://static.rust-lang.org/dist/${name}-${version}-${stdenv.hostPlatform.config}.tar.xz";
        inherit hash;
      }
    ) hashes.${stdenv.hostPlatform.system};
    sourceRoot = ".";
    nativeBuildInputs = [ autoPatchelfHook ];
    buildInputs = [
      zlib
      stdenv.cc.cc.lib
    ];
    dontConfigure = true;
    dontBuild = true;
    dontStrip = true;
    installPhase = ''
      for d in */; do
        bash "$d/install.sh" --prefix=$out --disable-ldconfig > /dev/null
      done
    '';
    # what buildRustPackage asks of a compiler
    passthru = {
      targetPlatforms = lib.platforms.linux;
      badTargetPlatforms = [ ];
    };
    meta.platforms = lib.platforms.linux;
  };
in
makeRustPlatform {
  cargo = rust;
  rustc = rust;
}
