# A data disk that comes back while the box runs is taken back without a
# restart (back.sh).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.disks.back;
  program = pkgs.writeShellApplication {
    name = "commonty-disk-back";
    runtimeInputs = [
      config.boot.zfs.package
      pkgs.coreutils
      pkgs.util-linux
      config.systemd.package
    ];
    text = builtins.readFile ./back.sh;
  };
in
{
  options.commonty.disks.back = {
    devices = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
      description = "Each data pool's own disk (pool name to device path): the only disks ever looked at.";
    };
    keyCommand = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Leaves a pool's key at /run/commonty/<pool>.key, given its name. null: a pool that must be unlocked stays out.";
    };
    units = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Services restarted once a disk is back, so they serve it again.";
    };
  };

  config = lib.mkIf (cfg.devices != { }) {
    systemd.services.commonty-disk-back = {
      description = "Take back a data disk that was plugged in again";
      after = [
        "local-fs.target"
        "commonty-forget-keys.service"
      ]
      # never beside the import at boot
      ++ map (pool: "zfs-import-${pool}.service") (lib.attrNames cfg.devices);
      environment = {
        UNITS = toString cfg.units;
        KEY_COMMAND = toString cfg.keyCommand;
      };
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${lib.getExe program} ${
          lib.escapeShellArgs (lib.mapAttrsToList (pool: device: "${pool}=${device}") cfg.devices)
        }";
      };
    };
    # every few minutes too: an event can be missed, or come before the disk answers
    systemd.timers.commonty-disk-back = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "5min";
        OnUnitInactiveSec = "10min";
      };
    };
    services.udev.extraRules = ''
      ACTION=="add", SUBSYSTEM=="block", TAG+="systemd", ENV{SYSTEMD_WANTS}+="commonty-disk-back.service"
    '';
  };
}
