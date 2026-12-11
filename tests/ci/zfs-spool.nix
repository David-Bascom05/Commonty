# The CI spool on ZFS, as on a box: each attempt's disks on a dataset of its
# own whose quota is the job's scratch (core/ci/executor/src/disks.rs)
{ config, pkgs, ... }:
{
  virtualisation.emptyDiskImages = [
    {
      size = 65536;
      driveConfig.deviceExtraOpts.serial = "ci0";
    }
  ];
  boot.supportedFilesystems = [ "zfs" ];
  boot.zfs.forceImportRoot = false;
  networking.hostId = "c1c1c1c1";
  environment.systemPackages = [ config.boot.zfs.package ];
  systemd.services.ci-spool-pool = {
    wantedBy = [ "multi-user.target" ];
    before = [ "commonty-ci-transport.service" ];
    requiredBy = [ "commonty-ci-transport.service" ];
    path = [ config.boot.zfs.package pkgs.coreutils pkgs.systemd ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      zpool create -f -O mountpoint=none -O compression=off tank /dev/disk/by-id/virtio-ci0
      zfs create -o mountpoint=/data tank/data
      # the spool's directories again, on the pool
      systemd-tmpfiles --create
    '';
  };
}
