# An enrolled box reporting to the alerts service, on a machine with a
# hardware watchdog: the one QEMU offers, which resets the machine
{ inputs, self }:
{ pkgs, lib, ... }@args:
let
  alerts = import ../alerts/alerts.nix { inherit inputs self; } args;
in
alerts
// {
  nodes = alerts.nodes // {
    box = {
      imports = [ alerts.nodes.box ];
      virtualisation.qemu.options = [ "-device i6300esb" ];
    };
  };
}
