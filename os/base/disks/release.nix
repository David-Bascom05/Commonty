# A data disk that failed under a running box leaves its pool suspended:
# unmounting it, or syncing it, would wait on the disk for ever, and every
# shutdown and update reboot with it. When the mounts would go, with a data
# pool its state calls broken, the rest is synced and the box goes down at once
# without touching that pool (release.sh).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  pools = config.commonty.disks.release;
in
{
  options.commonty.disks.release = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = "Data pools, each mounted at /disks/<pool>, let go of at shutdown when not whole.";
  };

  # zed can be stuck in a call to a dead pool, deaf to every signal: systemd
  # would wait its 90 seconds four times over before going on without it
  config.systemd.services.zfs-zed = lib.mkIf (pools != [ ]) {
    serviceConfig.TimeoutStopSec = "5s";
  };

  config.systemd.services.commonty-data-pools-release = lib.mkIf (pools != [ ]) {
    description = "Let go of failed data disks at shutdown";
    wantedBy = [ "multi-user.target" ];
    after = map (p: "disks-${p}.mount") pools ++ [ "local-fs.target" ];
    # stopped after every service (they come after basic.target), when the
    # mounts would go
    before = [
      "basic.target"
      "shutdown.target"
    ];
    conflicts = [ "shutdown.target" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${pkgs.coreutils}/bin/true";
      TimeoutStopSec = "20s";
      ExecStop = "${
        pkgs.writeShellApplication {
          name = "commonty-data-pools-release";
          runtimeInputs = [
            pkgs.util-linux
            pkgs.coreutils
            pkgs.gawk
            config.systemd.package
          ];
          text = builtins.readFile ./release.sh;
        }
      }/bin/commonty-data-pools-release ${toString pools}";
    };
  };
}
