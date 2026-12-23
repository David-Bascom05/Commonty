# A runner image's disk: a NixOS guest configuration (guest.nix, or one in
# images/) made into a qcow2 disk the executor boots per job.
{
  pkgs,
  lib,
  configuration ? ./guest.nix,
  diskSize ? 8192,
  name ? "commonty-ci-nixos-guest",
}:
let
  guest = import (pkgs.path + "/nixos") {
    system = pkgs.stdenv.hostPlatform.system;
    configuration = {
      imports = [ configuration ];
      # empty but in a VM test's package set (core/test-build)
      nixpkgs.overlays = lib.optional (pkgs ? commontyTestBuild) pkgs.commontyTestBuild.overlay;
    };
  };
in import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
  inherit pkgs lib name diskSize;
  inherit (guest) config;
  format = "qcow2";
  # BIOS for QEMU, UEFI for Cloud Hypervisor (guest.nix)
  partitionTableType = "hybrid";
  # the engines its guest boots and talks on, read into the box's catalog
  # (os/services/ci/images.nix): an image without this file is QEMU's alone
  postVM = ''
    echo '["qemu","cloud-hypervisor"]' > $out/engines.json
  '';
}
