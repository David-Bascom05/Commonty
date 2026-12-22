{ inputs, self, storageModule ? ../../os/services/storage }:
{ pkgs, lib, ... }:
let
  package = self.packages.${pkgs.stdenv.hostPlatform.system}.storage;
  owner = lib.concatStrings (lib.replicate 32 "11");
in {
  nodes.machine = { config, ... }: {
    imports = [ storageModule ];
    virtualisation.memorySize = 2048;
    virtualisation.emptyDiskImages = [ 1024 ];
    boot.supportedFilesystems = [ "zfs" ];
    boot.kernelParams = [ "zfs.zfs_arc_max=67108864" ];
    networking.hostId = "c0ffee01";
    systemd.services.test-retention-pool = {
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-retention.service" ];
      path = [ pkgs.coreutils config.boot.zfs.package config.systemd.package ];
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        set -eu
        zpool create -f -O mountpoint=none retention /dev/vdb
        zfs create -o mountpoint=/data retention/data
        zfs create -o mountpoint=/disks/retention -o quota=16M retention/small
        mkdir -p /data/storage/o/${owner}/pieces
        printf 'legacy encrypted payload' > /data/storage/o/${owner}/pieces/legacy
        chown -R commonty-storage:commonty-storage /data/storage
        chmod -R u+rwX,go-rwx /data/storage
        systemd-tmpfiles --create --prefix=/data
      '';
    };
    systemd.services.commonty-retention = {
      requires = [ "test-retention-pool.service" ];
      after = [ "test-retention-pool.service" ];
    };
    systemd.timers.commonty-retention-snapshots.wantedBy = lib.mkForce [];
    commonty.storage = {
      enable = true;
      inherit package;
      ownersFile = "${pkgs.writeText "retention-test-owner" owner}";
      transport = false;
      publicRelay.enable = false;
      diskDirs = [ "/disks/retention/storage" ];
      diskStates = [];
      retentionReserveBytes = 1024 * 1024;
    };
    # This test isolates the retention boundary; TPM enrollment is exercised
    # by the separate storage-boxes VM suite.
    systemd.services.commonty-storage.serviceConfig.ExecStartPre = lib.mkForce [
      "${package}/bin/commonty-storage-box key"
    ];
    environment.etc."retention-fixture.json".source = ./retention-fixture.json;
    environment.systemPackages = [ package pkgs.python3 pkgs.util-linux config.boot.zfs.package ];
  };
  passthru.scriptEnv = { inherit owner; };
}
