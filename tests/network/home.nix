# The program that looks at a box's home (docs/design/compute.md, Devices at
# home), on a made-up home network inside one machine: home-lan.py.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  storage = pkgs.callPackage ../../core/storage/package.nix { };
in
{
  passthru.scriptEnv = {
    look = "${pkgs.python3}/bin/python3 ${./home-lan.py} ${storage}/bin/commonty-storage-box";
  };
  nodes.machine = {
    networking.firewall.enable = false;
    environment.systemPackages = [
      pkgs.iproute2
      pkgs.util-linux
    ];
  };
}
