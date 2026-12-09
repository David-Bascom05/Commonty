# A data disk that failed under a running box leaves its pool suspended:
# unmounting it, or syncing it, would wait on the disk for ever, and every
# shutdown and update reboot with it. Before the mounts go, each data pool its
# state calls broken is let go of at once (a lazy unmount: nothing waits on
# it), so the box stops as if the disk were not there.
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

  config.systemd.services.commonty-data-pools-release = lib.mkIf (pools != [ ]) {
    description = "Let go of failed data disks at shutdown";
    wantedBy = [ "multi-user.target" ];
    after = map (p: "disks-${p}.mount") pools ++ [ "local-fs.target" ];
    before = [ "shutdown.target" ];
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
          ];
          text = builtins.readFile ./release.sh;
        }
      }/bin/commonty-data-pools-release ${toString pools}";
    };
  };
}
