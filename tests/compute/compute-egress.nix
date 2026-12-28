# A hosted VM's traffic (the compute user's sockets) reaches the internet and
# nothing of the box's home: not a LAN on a public-looking range, not the
# home's global IPv6 prefix, not the box's own addresses, not port 25 or a
# mining port; and a network the box joins later is refused within seconds.
{ inputs, self }:
{ lib, pkgs, ... }:
let
  addr = iface: v4: v6: {
    networking.interfaces.${iface} = {
      ipv4.addresses = lib.mkForce (map (a: { address = a; prefixLength = 24; }) v4);
      ipv6.addresses = lib.mkForce (map (a: { address = a; prefixLength = 64; }) v6);
    };
  };
  web = ports: {
    networking.firewall.enable = false;
    systemd.services = lib.listToAttrs (map (p: lib.nameValuePair "web${toString p}" {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server ${toString p} --bind ::";
    }) ports);
  };
in
{
  nodes.box = lib.mkMerge [
    {
      imports = [ ../../os/services/compute ];
      commonty.compute.enable = true;
      virtualisation.vlans = [ 1 2 ];
      networking.useDHCP = false;
      networking.firewall.enable = false;
      networking.defaultGateway = { address = "81.2.0.1"; interface = "eth2"; };
      environment.systemPackages = [ pkgs.curl ];
      # the rules fail to load at boot, until the test allows it
      systemd.services.commonty-compute-firewall.serviceConfig.ExecStartPre = "${pkgs.coreutils}/bin/test -e /run/rules-may-load";
    }
    (addr "eth1" [ "44.10.0.5" ] [ "2a02:1234:5678::5" ])
    (addr "eth2" [ "81.2.0.5" ] [ ])
    (web [ 8080 ])
  ];
  # the home: a LAN on a public-looking range, with a global IPv6 prefix
  nodes.lan = lib.mkMerge [
    { virtualisation.vlans = [ 1 ]; networking.useDHCP = false; }
    (addr "eth1" [ "44.10.0.7" "45.0.0.7" ] [ "2a02:1234:5678::7" ])
    (web [ 80 ])
  ];
  nodes.router = lib.mkMerge [
    {
      virtualisation.vlans = [ 2 3 ];
      networking.useDHCP = false;
      networking.firewall.enable = false;
      boot.kernel.sysctl."net.ipv4.ip_forward" = 1;
    }
    (addr "eth1" [ "81.2.0.1" ] [ ])
    (addr "eth2" [ "1.2.3.1" ] [ ])
  ];
  nodes.internet = lib.mkMerge [
    {
      virtualisation.vlans = [ 3 ];
      networking.useDHCP = false;
      networking.defaultGateway = { address = "1.2.3.1"; interface = "eth1"; };
    }
    (addr "eth1" [ "1.2.3.4" ] [ ])
    (web [ 80 25 3333 ])
  ];
}
