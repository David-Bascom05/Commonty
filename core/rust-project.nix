# Rust as the Rust project ships it, with the standard library for `targets`:
# nixpkgs' rustc has it for this machine alone (app/android.nix, core/nas)
{ pkgs }:
{ name, targets }:
let
  version = "1.95.0";
  component =
    part: target: hash:
    pkgs.fetchurl {
      url = "https://static.rust-lang.org/dist/${part}-${version}-${target}.tar.xz";
      inherit hash;
    };
  std = {
    aarch64-linux-android = "sha256-3l6PpdlVgJiR7qd2goEfyQvnBfeIg72UBx6Y9ac40Fs=";
    armv7-linux-androideabi = "sha256-YeleFEmGxS/5+i/jwkmmiyvyaK2you64HYDBgOQwJ/E=";
    x86_64-linux-android = "sha256-d7jivkpueEpjzXfelEhkyARN301cfVb2Y62oo4qDGcQ=";
    aarch64-unknown-linux-musl = "sha256-9nEEFu2afVzyoV76dh63mh3utD+ZYbvgXMl77E75Bko=";
    x86_64-unknown-linux-musl = "sha256-ruVAq/Eykg95HveBSJhRoHjWnf9JP7Yo1JwdVz+Suzo=";
  };
in
pkgs.stdenv.mkDerivation {
  pname = name;
  inherit version;
  srcs = [
    (component "rustc" "x86_64-unknown-linux-gnu" "sha256-hCaj0XClh59WgvX73QJKF3mzlR57q6aFry1twypt/BU=")
    (component "cargo" "x86_64-unknown-linux-gnu" "sha256-507dLPfQ8fE4O08A65DIQ3ULxInizPchTmR2Z4qQdCU=")
    (component "clippy" "x86_64-unknown-linux-gnu" "sha256-rHebyYOd1HGAgGsTPk4lY8SjRxYoTNW4/t6O8on0Uso=")
    (component "rust-std" "x86_64-unknown-linux-gnu" "sha256-BH6nCYgD01APoQcunO5Tkml+IVJVWeRFgSiiv4dKo4I=")
  ]
  ++ map (t: component "rust-std" t std.${t}) targets;
  sourceRoot = ".";
  nativeBuildInputs = [ pkgs.autoPatchelfHook ];
  buildInputs = [
    pkgs.zlib
    pkgs.stdenv.cc.cc.lib
  ];
  dontConfigure = true;
  dontBuild = true;
  dontStrip = true;
  # only the compiler's own programs and libraries run here; the targets'
  # libraries are linked into what is built, never loaded on this machine
  dontAutoPatchelf = true;
  installPhase = ''
    for d in */; do
      bash "$d/install.sh" --prefix=$out --disable-ldconfig > /dev/null
    done
    addAutoPatchelfSearchPath $out/lib ${pkgs.zlib}/lib ${pkgs.stdenv.cc.cc.lib}/lib
    autoPatchelf -- $out/bin $out/lib/*.so* $out/libexec $out/lib/rustlib/x86_64-unknown-linux-gnu/bin
  '';
}
