# What every remote computer's NixOS image has (docs/design/compute.md,
# Remote computers), the NixOS image's and the game servers' alike: QEMU's
# guest profile, the guest agent, the serial port as the rescue console,
# /home on the second disk (made the first time and grown with it, so a
# rebuild keeps it), and the NICs from the first-boot seed
# (core/compute/box/src/seed.rs): the internet's by DHCP, each private
# network's static.
{ lib, modulesPath, pkgs, config, ... }:
{
  imports = [ (modulesPath + "/profiles/qemu-guest.nix") ];

  # BIOS (QEMU) and UEFI (Cloud Hypervisor) both boot it: a hybrid disk
  # (images/default.nix), GRUB on both, no menu wait
  boot.loader.grub.device = "/dev/vda";
  boot.loader.grub.efiSupport = true;
  boot.loader.grub.efiInstallAsRemovable = true;
  boot.loader.timeout = 0;
  fileSystems."/boot" = { device = "/dev/disk/by-label/ESP"; fsType = "vfat"; options = [ "umask=0077" ]; };
  # on Cloud Hypervisor the guest agent and the game channel are vsock ports
  # (docs/design/compute.md, VM engines); a process of the guest's own never
  # reaches them over vsock's loopback
  boot.kernelModules = [ "vmw_vsock_virtio_transport" ];
  boot.blacklistedKernelModules = [ "vsock_loopback" ];
  systemd.services.commonty-guest-agent = {
    description = "The guest agent on vsock (Cloud Hypervisor)";
    wantedBy = [ "multi-user.target" ];
    after = [ "systemd-modules-load.service" ];
    unitConfig.ConditionPathExistsGlob = "/sys/bus/virtio/drivers/vmw_vsock_virtio_transport/virtio*";
    serviceConfig = {
      ExecStart = "${config.services.qemuGuest.package}/bin/qemu-ga --statedir /run/qemu-ga-vsock -m vsock-listen -p 3:1024";
      RuntimeDirectory = "qemu-ga-vsock";
      Restart = "always";
      RestartSec = 1;
    };
  };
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

  # the rescue console shows what goes wrong
  services.journald.extraConfig = ''
    ForwardToConsole=yes
    TTYPath=/dev/ttyS0
    MaxLevelConsole=notice
  '';

  documentation.enable = false;
}
