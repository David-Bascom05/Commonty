# The control Worker, as Cloudflare runs it (core/wasm.nix). Its tests stay in
# package.nix.
{
  lib,
  pkgs,
  callPackage,
}:
callPackage ../wasm.nix {
  source = (import ../rust.nix { inherit pkgs lib; }).alone "commonty-control-worker";
}
