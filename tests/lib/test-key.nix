# For testing the disks alone: the keys lie in the clear on the boot
# partition. A real box makes them from its TPM and the unlock service
# (os/base/disks/unlock)
{ config, pkgs, ... }:
{
  commonty.unlock.enable = false;

  # what `commonty install` runs inside the new system, to give its pools keys
  environment.systemPackages = [
    (pkgs.writeShellApplication {
      name = "commonty-install-key";
      runtimeInputs = [ config.boot.zfs.package ];
      text = ''
        mkdir -p /boot/test-keys /run/commonty
        for pool in ${toString config.commonty.disks.pools}; do
          head -c 32 /dev/urandom >"/boot/test-keys/$pool.key"
          cp "/boot/test-keys/$pool.key" "/run/commonty/$pool.new"
          zfs change-key -o keyformat=raw -o "keylocation=file:///run/commonty/$pool.new" "$pool/enc"
          zfs set "keylocation=file:///run/commonty/$pool.key" "$pool/enc"
        done
      '';
    })
  ];

  boot.initrd.kernelModules = [
    "vfat"
    "nls_cp437"
    "nls_iso8859-1"
  ];
  boot.initrd.systemd.extraBin.cp = "${pkgs.coreutils}/bin/cp";
  boot.initrd.systemd.services.test-disk-key = {
    wantedBy = [ "initrd.target" ];
    before = [ "zfs-import-tank.service" ];
    after = [ "systemd-udevd.service" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig.Type = "oneshot";
    script = ''
      udevadm wait --timeout=60 /dev/disk/by-id/virtio-system-part1
      mkdir -p /esp /run/commonty
      mount -o ro /dev/disk/by-id/virtio-system-part1 /esp
      cp /esp/test-keys/*.key /run/commonty/
      umount /esp
    '';
  };
}
