# A box as its owner's devices' way to the internet (docs/design/
# network-way-out.md), with the box's own units: way-out-box.py.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  storage = pkgs.callPackage ../../core/storage/package.nix { };
in
{
  passthru.scriptEnv = {
    look = "${pkgs.python3}/bin/python3 ${./way-out-box.py} ${storage}/bin/commonty-storage-box units";
  };
  nodes.machine = {
    imports = [ ../../os/services/storage ];
    commonty.storage = {
      enable = true;
      package = storage;
      ownersFile = "${pkgs.writeText "way-out-test-owner" ""}";
      transport = false;
      publicRelay.enable = false;
      diskDirs = [ "/var/lib/way-out-test" ];
      diskStates = [ ];
      wayOut = true;
    };
    # the script speaks to the program in its place
    systemd.services.commonty-storage.wantedBy = lib.mkForce [ ];
    systemd.services.commonty-retention.enable = false;
    networking.firewall.enable = false;
    # nobody else sets addresses on the made-up home
    networking.dhcpcd.enable = false;
    # the made-up home's router, which the script begins
    networking.nameservers = [ "192.168.7.1" ];
    environment.systemPackages = [
      pkgs.iproute2
      pkgs.nftables
    ];
  };
}
