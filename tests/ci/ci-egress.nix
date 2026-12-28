# A CI job's network (docs/design/ci.md, Job isolation): outward only. The
# job reaches a server on the internet (web, git and DNS), and not the box
# itself, its LAN (one on public addresses either), the engine's gateway, or
# port 25 and a mining port anywhere, on each engine (ci-egress-qemu: QEMU's user-mode
# network; here: passt behind Cloud Hypervisor), both under the box's
# egress firewall.
{ inputs, self, engine ? "cloud-hypervisor" }:
{ lib, pkgs, ... }:
let
  # the home, the router and the internet of the hosted computers' test
  around = (import ../compute/compute-egress.nix { inherit inputs self; } { inherit lib pkgs; }).nodes;
  addr = iface: v4: {
    networking.interfaces.${iface}.ipv4.addresses = lib.mkForce (map (a: { address = a; prefixLength = 24; }) v4);
  };
  # answers any DNS question with 1.2.3.4
  dns = pkgs.writeText "dns.py" ''
    import socket
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("0.0.0.0", 53))
    while True:
        q, who = s.recvfrom(512)
        s.sendto(q[:2] + b"\x81\x80\x00\x01\x00\x01\x00\x00\x00\x00" + q[12:]
                 + b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04\x01\x02\x03\x04", who)
  '';
in
{
  imports = [ (import ./ci-vm.nix { inherit inputs self engine; network = "Outbound"; }) ];
  name = lib.mkForce (if engine == "qemu" then "ci-egress-qemu" else "ci-egress");
  containers.box = lib.mkMerge [
    {
      virtualisation.vlans = [ 1 2 ];
      networking.useDHCP = false;
      networking.firewall.enable = false;
      networking.defaultGateway = { address = "81.2.0.1"; interface = "eth2"; };
      # the rules fail to load at boot, until the test allows it
      systemd.services.commonty-ci-firewall.serviceConfig.ExecStartPre = "${pkgs.coreutils}/bin/test -e /run/rules-may-load";
      systemd.services.web8080 = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server 8080 --bind 0.0.0.0 --directory ${pkgs.writeTextDir "ok" "reached"}";
      };
    }
    (addr "eth1" [ "44.10.0.5" "192.168.1.5" ])
    (addr "eth2" [ "81.2.0.5" ])
  ];
  nodes.internet = lib.mkMerge [ around.internet {
    environment.systemPackages = [ pkgs.git ];
    systemd.services = {
      web443 = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server 443 --bind ::";
      };
      dns = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 ${dns}";
      };
      git = {
        wantedBy = [ "multi-user.target" ];
        path = [ pkgs.git ];
        script = ''
          git init -q -b main /srv/repo
          git -C /srv/repo -c user.name=a -c user.email=a@example.invalid commit -q --allow-empty -m a
          exec git daemon --export-all --base-path=/srv /srv/repo
        '';
      };
    };
  } ];
  nodes.router = around.router;
  # the box's home, on public addresses and on private ones
  nodes.lan = lib.mkMerge [ around.lan {
    networking.interfaces.eth1.ipv4.addresses = lib.mkOverride 40 (map (a: { address = a; prefixLength = 24; }) [ "44.10.0.7" "45.0.0.7" "192.168.1.7" ]);
  } ];
}
