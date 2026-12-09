# A data disk that dies under a running box: the box shuts down within a
# minute all the same (os/base/disks/release.nix). Quick, without an install.
{ inputs, self }:
{ pkgs, lib, ... }:
{
  nodes.box =
    { config, ... }:
    {
      imports = [ ../../os/base/disks/release.nix ];
      commonty.disks.release = [ "data0" ];
      virtualisation.emptyDiskImages = [
        {
          size = 512;
          driveConfig.deviceExtraOpts.serial = "data0";
        }
      ];
      boot.supportedFilesystems = [ "zfs" ];
      networking.hostId = "5a7e0099";
      environment.systemPackages = [ config.boot.zfs.package ];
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
          zpool create -f -o failmode=continue -O mountpoint=none data0 /dev/disk/by-id/virtio-data0
          zfs create -o mountpoint=/disks/data0 data0/data
          echo kept > /disks/data0/proof
        '';
      };
    };
}
