# The OS images a box offers remote computers, one <os>.qcow2 each
# (commonty-compute-box's `images`). The box copies one into its own state the
# first time a computer is made from it, so a disk's backing file outlives
# the release that brought it.
{ pkgs, lib }:
let
  nixos = import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
    inherit pkgs lib;
    name = "commonty-compute-nixos";
    config =
      (import (pkgs.path + "/nixos") {
        system = pkgs.stdenv.hostPlatform.system;
        configuration = ./nixos.nix;
      }).config;
    format = "qcow2";
    partitionTableType = "legacy";
    diskSize = "auto";
    additionalSpace = "512M";
  };
in
pkgs.runCommand "commonty-compute-images" { } ''
  mkdir $out
  ln -s ${nixos}/nixos.qcow2 $out/nixos.qcow2
''
