# Two boxes, each behind its own NAT router, a relay on a box out on the
# internet and the Cloudflare relay beside it (docs/design/transport.md, What
# it must show). Pieces go directly once the NATs are punched through, then
# through the box relay when punching is blocked, then through Cloudflare
# when no box relays. Then box1's router maps ports for it (NAT-PMP, PCP,
# UPnP, as a home router does), and box1 becomes a relay once box2, of
# another home, reaches it from outside (Members-only relay addresses).
{ inputs, self }:
{ pkgs, lib, ... }:
let
  nat = pkgs.callPackage ../../core/transport/package.nix { testing = true; };
  # vlan 1 is the internet; each home its own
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
    };
  router = home: {
    virtualisation.vlans = [
      1
      (home + 1)
    ];
    networking.interfaces.eth1.ipv4.addresses = lib.mkForce [
      {
        address = "10.0.0.${toString (home * 10)}";
        prefixLength = 24;
      }
    ];
    networking.interfaces.eth2.ipv4.addresses = lib.mkForce [
      {
        address = "192.168.${toString home}.1";
        prefixLength = 24;
      }
    ];
    # as a home router: what comes in unasked is dropped before it is
    # tracked, so a peer's early probe does not take the port the box's own
    # mapping needs (Linux would then map the box to another port)
    networking.firewall.enable = true;
    networking.nftables.enable = true;
    networking.nat = {
      enable = true;
      externalInterface = "eth1";
      internalInterfaces = [ "eth2" ];
    };
    environment.systemPackages = [ pkgs.nftables ];
  };
  box = home: {
    imports = [ (on (home + 1) "192.168.${toString home}.2") ];
    # no QEMU user network: its address is the same in every VM and would
    # read as a network both boxes share
    virtualisation.qemu.networkingOptions = lib.mkForce [ ];
    networking.defaultGateway = {
      address = "192.168.${toString home}.1";
      interface = "eth1";
    };
    networking.firewall.enable = false;
    environment.systemPackages = [
      nat
      pkgs.curl
    ];
  };
  # a home router that maps ports when asked (miniupnpd), for home 1 only
  mapping = {
    services.miniupnpd = {
      enable = true;
      externalInterface = "eth1";
      internalIPs = [ "eth2" ];
      natpmp = true;
      # the test's internet is 10.0.0.0/24
      appendConfig = ''
        ext_allow_private_ipv4=yes
        allow 1-65535 192.168.1.0/24 1-65535
      '';
    };
    networking.firewall.trustedInterfaces = [ "eth2" ];
  };
in
{
  nodes = {
    relay = {
      imports = [ (on 1 "10.0.0.1") ];
      networking.firewall.enable = false;
      environment.systemPackages = [ nat ];
    };
    cloud = {
      imports = [ (on 1 "10.0.0.2") ];
      networking.firewall.enable = false;
      environment.systemPackages = [ nat ];
    };
    nat1 = {
      imports = [
        (router 1)
        mapping
      ];
    };
    nat2 = router 2;
    box1 = box 1;
    box2 = box 2;
  };
}
