{ lib, ... }:
{
  system.stateVersion = "26.05";

  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    trusted-users = [ "root" ];
  };
  nix.channel.enable = false;
  # a box does not carry the whole of nixpkgs' source around
  nixpkgs.flake = {
    setFlakeRegistry = false;
    setNixPath = false;
  };

  zramSwap.enable = true;
  swapDevices = lib.mkForce [ ];

  # a box that hangs resets itself, where it has a watchdog
  systemd.settings.Manager = {
    RuntimeWatchdogSec = "30s";
    RebootWatchdogSec = "10min";
  };

  # a server: it never sleeps, and a laptop's lid means nothing
  systemd.targets =
    lib.genAttrs
      [
        "sleep"
        "suspend"
        "hibernate"
        "hybrid-sleep"
      ]
      (_: {
        enable = false;
      });
  services.logind.settings.Login = {
    HandleLidSwitch = "ignore";
    HandleLidSwitchExternalPower = "ignore";
  };

  time.timeZone = "UTC";
}
