# The OS images a box offers remote computers, one <os>.qcow2 each
# (commonty-compute-box's `images`). The box copies one into its own state the
# first time a computer is made from it, so a disk's backing file outlives
# the release that brought it. `os`: nixos (nixos.nix) or games (games.nix,
# a game server's); `extraModules`: modules a test adds to it. Ubuntu,
# Debian and Fedora are the distribution's own image with our layer (cloud.nix).
{ pkgs, lib, inputs, os ? "nixos", extraModules ? [ ] }:
let
  image = import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
    inherit pkgs lib;
    name = "commonty-compute-${os}";
    config =
      (import (pkgs.path + "/nixos") {
        system = pkgs.stdenv.hostPlatform.system;
        configuration = {
          imports = [ (./. + "/${os}.nix") ../../../os/base/system/kernel.nix ] ++ extraModules;
          _module.args = { inherit inputs; };
        };
      }).config;
    format = "qcow2";
    partitionTableType = "legacy";
    diskSize = "auto";
    additionalSpace = "512M";
  };
in
if builtins.elem os [ "ubuntu" "debian" "fedora" ] then
  import (./. + "/${os}.nix") { inherit pkgs lib; }
else
pkgs.runCommand "commonty-compute-images-${os}" { } ''
  mkdir $out
  ln -s ${image}/nixos.qcow2 $out/${os}.qcow2
''
