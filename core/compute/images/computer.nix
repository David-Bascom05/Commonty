# What every remote computer's NixOS image has (docs/design/compute.md,
# Remote computers), the NixOS image's and the game servers' alike: QEMU's
# guest profile, the guest agent, the serial port as the rescue console,
# /home on the second disk (made the first time and grown with it, so a
# rebuild keeps it), and the NICs from the first-boot seed
# (core/compute/box/src/seed.rs): the internet's by DHCP, each private
# network's static.
{ config, lib, modulesPath, ... }:
{
  imports = [ (modulesPath + "/profiles/qemu-guest.nix") ];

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
  # autoFormat and autoResize are options of the mount: an image that replaces
  # the list keeps them
  assertions = map (o: {
    assertion = lib.elem o config.fileSystems."/home".options;
    message = "/home's options leave out ${o}";
  }) [ "x-systemd.makefs" "x-systemd.growfs" ];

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

  # the rescue console shows what goes wrong
  services.journald.extraConfig = ''
    ForwardToConsole=yes
    TTYPath=/dev/ttyS0
    MaxLevelConsole=notice
  '';

  documentation.enable = false;
}
