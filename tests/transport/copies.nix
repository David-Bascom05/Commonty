# Copies across homes (docs/design/addresses.md, Copies across homes): four
# boxes, two behind each of two NAT routers, a relay on a box out on the
# internet and the Cloudflare relay stand-in beside it. No Worker, no
# controller: the boxes work out homes from where each other's connections
# come from, place a stand-in public site's two copies from the book, beat to
# each other over the transport, and each is a front door for the site.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  nat = pkgs.callPackage ../../core/transport/package.nix { testing = true; };
  on = vlan: ip: {
    virtualisation.vlans = [ vlan ];
    networking.interfaces.eth1.ipv4.addresses = lib.mkForce [
      {
        address = ip;
        prefixLength = 24;
      }
    ];
  };
  router = home: {
    virtualisation.memorySize = 384;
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
    environment.systemPackages = [ pkgs.nftables ];
  };
  box = home: n: {
    imports = [ (on (home + 1) "192.168.${toString home}.${toString (n + 1)}") ];
    virtualisation.memorySize = 512;
    # no QEMU user network: its address is the same in every VM and would
    # read as a network every box shares
    virtualisation.qemu.networkingOptions = lib.mkForce [ ];
    networking.defaultGateway = {
      address = "192.168.${toString home}.1";
      interface = "eth1";
    };
    networking.firewall.enable = false;
    environment.systemPackages = [
      nat
      pkgs.curl
      pkgs.jq
    ];
  };
in
{
  nodes = {
    relay = {
      virtualisation.memorySize = 384;
      imports = [ (on 1 "20.0.0.1") ];
      networking.firewall.enable = false;
      environment.systemPackages = [ nat ];
    };
    cloud = {
      virtualisation.memorySize = 384;
      imports = [ (on 1 "20.0.0.2") ];
      networking.firewall.enable = false;
      environment.systemPackages = [ nat ];
    };
    nat1 = router 1;
    nat2 = router 2;
    box1 = box 1 1;
    box2 = box 1 2;
    box3 = box 2 1;
    box4 = box 2 2;
  };
}
