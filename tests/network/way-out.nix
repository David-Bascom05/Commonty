# A box as its owner's devices' way to the internet (docs/design/
# network-way-out.md), with the box's own units: way-out-box.py. And what the
# two programs that take data from outside, it and the one that looks at the
# home, may not reach on the box: from-inside.py.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  storage = pkgs.callPackage ../../core/storage/package.nix { };
in
{
  passthru.scriptEnv = {
    look = "${pkgs.python3}/bin/python3 ${./way-out-box.py} ${storage}/bin/commonty-storage-box units";
    full = "${pkgs.python3}/bin/python3 ${./way-out-full.py}";
    inside = "${pkgs.python3}/bin/python3 ${./from-inside.py}";
    connect = "${pkgs.python3}/bin/python3 -c 'import socket,sys; socket.socket(socket.AF_UNIX).connect(sys.argv[1])'";
  };
  nodes.machine = {
    # a small box's
    virtualisation.memorySize = 4096;
    imports = [ ../../os/services/storage ];
    commonty.storage = {
      enable = true;
      package = storage;
      ownersFile = "${pkgs.writeText "way-out-test-owner" (lib.concatStrings (lib.replicate 32 "11"))}";
      transport = false;
      publicRelay.enable = false;
      diskDirs = [ "/var/lib/way-out-test" ];
      diskStates = [ ];
      wayOut = true;
      homeDevices = true;
    };
    # the script speaks to the program in its place
    systemd.services.commonty-storage.wantedBy = lib.mkForce [ ];
    networking.firewall.enable = false;
    # nobody else sets addresses on the made-up home
    networking.dhcpcd.enable = false;
    # the made-up home's router, which the script begins
    networking.nameservers = [ "192.168.7.1" ];
    environment.systemPackages = [
      pkgs.iproute2
      pkgs.nftables
      pkgs.procps
    ];
  };
}
