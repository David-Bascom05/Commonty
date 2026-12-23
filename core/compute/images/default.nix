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
        configuration = {
          imports = [ (./. + "/${os}.nix") ];
          # empty but in a VM test's package set (core/test-build)
          nixpkgs.overlays = lib.optional (pkgs ? commontyTestBuild) pkgs.commontyTestBuild.overlay;
        };
      }).config;
    format = "qcow2";
    partitionTableType = "legacy";
    diskSize = "auto";
    additionalSpace = "512M";
  };
in
pkgs.runCommand "commonty-compute-images-${os}" { } ''
  mkdir $out
  ln -s ${image}/nixos.qcow2 $out/${os}.qcow2
''
