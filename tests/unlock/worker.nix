# The stand-in for the unlock service, which is also the house's router: the
# box gets its address from here, whatever it is
{ pkgs, ... }:
let
  python = pkgs.python3.withPackages (p: [ p.cryptography ]);
in
{
  networking = {
    firewall.enable = false;
    interfaces.eth1.ipv4.addresses = pkgs.lib.mkForce [
      {
        address = "192.168.1.250";
        prefixLength = 24;
      }
    ];
  };
  services.dnsmasq = {
    enable = true;
    resolveLocalQueries = false;
    settings = {
      interface = "eth1";
      bind-interfaces = true;
      port = 0;
      dhcp-range = "192.168.1.100,192.168.1.150,1h";
      dhcp-authoritative = true;
    };
  };
  systemd.services.unlock = {
    wantedBy = [ "multi-user.target" ];
    serviceConfig.ExecStart = "${python}/bin/python3 ${./worker.py}";
  };
}
