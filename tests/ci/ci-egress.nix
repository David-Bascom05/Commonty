# A CI job's network (docs/design/ci.md, Job isolation): outward only. The
# job reaches a server on the internet, and not the box itself, its LAN or
# the engine's gateway, on each engine (ci-egress-qemu: QEMU's user-mode
# network; here: passt behind Cloud Hypervisor), both under the box's
# egress firewall.
{ inputs, self, engine ? "cloud-hypervisor" }:
{ lib, pkgs, ... }:
let
  addr = iface: v4: {
    networking.interfaces.${iface}.ipv4.addresses = lib.mkForce (map (a: { address = a; prefixLength = 24; }) v4);
  };
  web = port: {
    networking.firewall.enable = false;
    systemd.services."web${toString port}" = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server ${toString port} --bind 0.0.0.0 --directory ${pkgs.writeTextDir "ok" "reached"}";
    };
  };
in
{
  imports = [ (import ./ci-vm.nix { inherit inputs self engine; network = "Outbound"; }) ];
  name = lib.mkForce (if engine == "qemu" then "ci-egress-qemu" else "ci-egress");
  containers.box = lib.mkMerge [
    {
      virtualisation.vlans = [ 1 2 ];
      networking.useDHCP = false;
      networking.firewall.enable = false;
    }
    (addr "eth1" [ "81.2.0.5" ])
    (addr "eth2" [ "192.168.1.5" ])
    (web 8080)
  ];
  # a server on the internet
  nodes.internet = lib.mkMerge [
    { virtualisation.vlans = [ 1 ]; networking.useDHCP = false; }
    (addr "eth1" [ "81.2.0.9" ])
    (web 80)
  ];
  # the box's home
  nodes.lan = lib.mkMerge [
    { virtualisation.vlans = [ 2 ]; networking.useDHCP = false; }
    (addr "eth1" [ "192.168.1.7" ])
    (web 80)
  ];
}
