# The NixOS image a remote computer can start from (docs/design/compute.md,
# Remote computers). The rest comes from the computer's first-boot seed
# (core/compute/box/src/seed.rs): the owner's login and keys, public DNS, and
# its NICs' settings: the internet's by DHCP, each private network's static.
# What the other OS images get from the seed, this one has built in: the
# guest agent, sshd, and /home on the second disk, made the first time and
# grown with it.
{ config, lib, pkgs, modulesPath, ... }:
{
  imports = [ (modulesPath + "/profiles/qemu-guest.nix") ];
  system.stateVersion = "25.11";

  boot.loader.grub.device = "/dev/vda";
  boot.growPartition = true;
  # the rescue console is the serial port
  boot.kernelParams = [ "console=ttyS0,115200" ];
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
    autoResize = true;
  };
  fileSystems."/home" = {
    device = "/dev/vdb";
    fsType = "ext4";
    autoFormat = true;
    autoResize = true;
    options = [ "nofail" "x-systemd.device-timeout=30s" ];
  };

  # the seed's network config, rendered for networkd: QEMU's network by
  # DHCP (its DNS relay would ask the box's resolvers, which the box
  # refuses, so the seed's public ones are used), the private networks'
  # NICs static with their own DNS for .internal
  services.cloud-init.enable = true;
  services.cloud-init.network.enable = true;
  services.qemuGuest.enable = true;
  networking.useNetworkd = true;
  networking.useDHCP = false;
  # QEMU's network (its MAC is fixed, qemu.rs WAN_MAC) set here, ahead of
  # cloud-init's file for it, which drops the seed's dhcp4-overrides: so
  # QEMU's DNS relay is never asked beside the public resolvers
  systemd.network.networks."05-commonty-wan" = {
    matchConfig.MACAddress = "52:54:00:00:00:01";
    networkConfig.DHCP = "ipv4";
    dhcpV4Config.UseDNS = false;
  };
  services.resolved.enable = true;
  networking.firewall.enable = true;

  # SSH is reached over the private networks: QEMU's own network takes
  # nothing in, so port 22 is open only there
  services.openssh = {
    enable = true;
    openFirewall = true;
    settings = {
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
      PermitRootLogin = "no";
    };
  };

  # the rescue console shows what goes wrong
  services.journald.extraConfig = ''
    ForwardToConsole=yes
    TTYPath=/dev/ttyS0
    MaxLevelConsole=notice
  '';

  # the box says when this computer's image has a newer version
  # (/run/commonty-image.json, docs/design/images.md, Computers)
  environment.loginShellInit = ''
    if [ -r /run/commonty-image.json ] && grep -q '"newer":true' /run/commonty-image.json; then
      echo "A newer version of this computer's image is ready: Reset system, keep my files, in the app's Computers page."
    fi
  '';

  users.mutableUsers = true;
  security.sudo.wheelNeedsPassword = false;
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  environment.systemPackages = with pkgs; [ git curl vim ];
  documentation.enable = false;
}
