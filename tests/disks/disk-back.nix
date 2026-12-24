# A data disk unplugged and plugged in again under a running box
# (os/base/disks/back.sh), with the real ZFS and udev. Quick, without an
# install: the pool is made with its key in a file, as os/base/disks makes it.
{ inputs, self }:
{ pkgs, ... }:
let
  # the serial makes the by-id path the same after the disk returns
  disk = "/dev/disk/by-id/virtio-data0";
in
{
  nodes.box =
    { config, ... }:
    {
      imports = [ ../../os/base/disks/back.nix ];
      commonty.disks.back = {
        devices.data0 = disk;
        units = [ "serves.service" ];
      };
      virtualisation.emptyDiskImages = [
        {
          size = 512;
          driveConfig.deviceExtraOpts = {
            serial = "data0";
            # what the test pulls it by
            id = "disk0";
          };
        }
      ];
      boot.supportedFilesystems = [ "zfs" ];
      networking.hostId = "5a7e0099";
      environment.systemPackages = [ config.boot.zfs.package ];
      # stands for the storage server: restarted when a disk is back
      systemd.services.serves = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig = {
          ExecStart = "${pkgs.coreutils}/bin/sleep infinity";
        };
      };
      systemd.services.test-pool = {
        wantedBy = [ "multi-user.target" ];
        path = [
          config.boot.zfs.package
          pkgs.coreutils
        ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
        };
        script = ''
          zpool create -f -o failmode=continue -O mountpoint=none data0 ${disk}
          head -c 32 /dev/urandom > /root/data0.key
          zfs create -o encryption=aes-256-gcm -o keyformat=raw -o keylocation=file:///root/data0.key -o mountpoint=none data0/enc
          zfs create -o mountpoint=legacy data0/enc/data
        '';
      };
      # (the VM's own disks replace any other `fileSystems`)
      virtualisation.fileSystems."/disks/data0" = {
        device = "data0/enc/data";
        fsType = "zfs";
        options = [
          "noauto"
          "nofail"
        ];
      };
    };
}
