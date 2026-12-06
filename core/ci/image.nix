{ pkgs, lib }:
let
  guest = import (pkgs.path + "/nixos") {
    system = pkgs.stdenv.hostPlatform.system;
    configuration = { imports = [ ./guest.nix ]; };
  };
in import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
  inherit pkgs lib;
  inherit (guest) config;
  format = "qcow2";
  diskSize = 8192;
  partitionTableType = "legacy";
  name = "commonty-ci-nixos-guest";
}
