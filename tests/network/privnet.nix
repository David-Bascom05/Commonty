# A member's private network across two homes (docs/design/compute.md,
# Networking): two boxes, each behind its own NAT router, carry alice's
# databases, her game server and her organisation's computer, each a VM's
# link in a network namespace (the TAP device QEMU would have, on the same
# socket). Her laptop joins through the OS interface and her tablet through
# the app's own network stack, on the internet beside our relay. Bob, a
# member of her organisation, joins from his own machine until the users log
# drops him; gus, a guest invited to her game server, and a stranger who
# claims a place on her network share a third.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  privnet = pkgs.callPackage ../../core/network/package.nix { testing = true; };
  # Postgres's programs by their store path, where they find their own files
  pgx = pkgs.writeShellScriptBin "pgx" ''
    p=$1; shift
    exec ${pkgs.postgresql}/bin/"$p" "$@"
  '';
  on =
    vlan: ip:
    {
      virtualisation.vlans = [ vlan ];
      networking.interfaces.eth1.ipv4.addresses = lib.mkForce [
        {
          address = ip;
          prefixLength = 24;
        }
      ];
      networking.firewall.enable = false;
      environment.systemPackages = [
        privnet
        pkgs.dnsutils
        pkgs.iproute2
        pgx
        pkgs.curl
      ];
    };
  router = home: {
    virtualisation.vlans = [
      1
      (home + 1)
    ];
    networking.interfaces.eth1.ipv4.addresses = lib.mkForce [
      {
        address = "20.0.0.${toString (home * 10)}";
        prefixLength = 24;
      }
    ];
    networking.interfaces.eth2.ipv4.addresses = lib.mkForce [
      {
        address = "192.168.${toString home}.1";
        prefixLength = 24;
      }
    ];
    networking.firewall.enable = true;
    networking.nftables.enable = true;
    networking.nat = {
      enable = true;
      externalInterface = "eth1";
      internalInterfaces = [ "eth2" ];
    };
  };
  box = home: {
    imports = [ (on (home + 1) "192.168.${toString home}.2") ];
    virtualisation.qemu.networkingOptions = lib.mkForce [ ];
    virtualisation.memorySize = 2048;
    networking.defaultGateway = {
      address = "192.168.${toString home}.1";
      interface = "eth1";
    };
    environment.systemPackages = [ pkgs.python3 ];
    users.users.pg = {
      isSystemUser = true;
      group = "pg";
    };
    users.groups.pg = { };
  };
in
{
  nodes = {
    outside = on 1 "20.0.0.1";
    bob = on 1 "20.0.0.3";
    guest = on 1 "20.0.0.4";
    nat1 = router 1;
    nat2 = router 2;
    box1 = box 1;
    box2 = box 2;
  };
}
