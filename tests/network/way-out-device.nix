# A computer whose internet goes through its owner's box (docs/design/
# network-way-out.md), on a café's Wi-Fi that wants to see it: ann's programs in
# her real systemd session, everything that leaves recorded: way-out-device.py.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  privnet = pkgs.callPackage ../../core/network/package.nix { testing = true; };
in
{
  passthru.scriptEnv = {
    privnet = "${privnet}/bin/commonty-privnet";
    cafe = "${pkgs.python3}/bin/python3 ${./way-out-cafe.py}";
  };
  nodes.machine = {
    users.users.ann = {
      isNormalUser = true;
      uid = 1000;
      linger = true;
    };
    users.users.ben = {
      isNormalUser = true;
      uid = 1001;
    };
    # she is at the computer, and may leave it with her programs running on
    services.getty.autologinUser = "ann";
    services.getty.autologinOnce = true;
    networking.firewall.enable = false;
    networking.dhcpcd.enable = false;
    # the name server the Wi-Fi gives
    networking.nameservers = [ "192.168.7.1" ];
    environment.systemPackages = [
      pkgs.iproute2
      pkgs.nftables
      pkgs.curl
      pkgs.python3
    ];
  };
}
