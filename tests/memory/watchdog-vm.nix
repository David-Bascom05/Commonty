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
      # with the chipset's own timer strapped off: QEMU's ICH9 timer can reset
      # the machine while its driver loads after a reset, and so a second
      # restart would hide why the first happened
      virtualisation.qemu.options = [
        "-device i6300esb"
        "-global ICH9-LPC.noreboot=true"
      ];
    };
  };
}
