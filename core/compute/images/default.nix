# The OS images a box offers remote computers, one <os>.qcow2 each
# (commonty-compute-box's `images`). The box copies one into its own state the
# first time a computer is made from it, so a disk's backing file outlives
# the release that brought it. `os`: nixos (nixos.nix) or games (games.nix,
# a game server's).
{ pkgs, lib, os ? "nixos" }:
let
  image = import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
    inherit pkgs lib;
    name = "commonty-compute-${os}";
    config =
      (import (pkgs.path + "/nixos") {
        system = pkgs.stdenv.hostPlatform.system;
        configuration = ./. + "/${os}.nix";
      }).config;
    format = "qcow2";
    # BIOS for QEMU, UEFI for Cloud Hypervisor (computer.nix); the engines
    # it boots on beside it, read by the compute service
    partitionTableType = "hybrid";
    postVM = ''
      echo '["qemu","cloud-hypervisor"]' > $out/engines.json
    '';
    diskSize = "auto";
    additionalSpace = "512M";
  };
in
pkgs.runCommand "commonty-compute-images-${os}" { } ''
  mkdir $out
  ln -s ${image}/nixos.qcow2 $out/${os}.qcow2
''
