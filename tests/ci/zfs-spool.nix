# The CI spool on ZFS, as on a box: each attempt's disks on a dataset of its
# own whose quota is the job's scratch (core/ci/executor/src/disks.rs). The
# box is a container (tests/lib/box-container.nix): the pool is a sparse file
# where the host's ZFS module can open it.
{ config, pkgs, ... }:
{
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
      truncate -s 64G /var/lib/commonty-test-zfs/ci0
      zpool create -f -O mountpoint=none -O compression=off tank /var/lib/commonty-test-zfs/ci0
      zfs create -o mountpoint=/data tank/data
      # the spool's directories again, on the pool
      systemd-tmpfiles --create
    '';
  };
}
