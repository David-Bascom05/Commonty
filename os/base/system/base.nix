{ lib, pkgs, ... }:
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

  # the drivers' firmware and the CPUs' microcode, as the old system's boxes
  # had them: without it AMD's GPU driver fails its init, and USB Ethernet,
  # Wi-Fi and Bluetooth run without their firmware
  hardware.enableRedistributableFirmware = true;
  hardware.cpu.amd.updateMicrocode = pkgs.stdenv.hostPlatform.isx86;
  hardware.cpu.intel.updateMicrocode = pkgs.stdenv.hostPlatform.isx86;

  zramSwap.enable = true;
  swapDevices = lib.mkForce [ ];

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
