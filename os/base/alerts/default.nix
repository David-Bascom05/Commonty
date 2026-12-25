# Telling the alerts service how this box is (docs/design/os.md, Alerts)
{
  config,
  lib,
  pkgs,
  ...
}:
let
  url = config.commonty.fleet.alertsUrl;
  report = pkgs.writeShellApplication {
    name = "commonty-report";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
      pkgs.gawk
      pkgs.gnugrep
      pkgs.gnused
      pkgs.jq
      pkgs.openssl
      pkgs.tpm2-tools
      config.boot.zfs.package
      config.systemd.package
    ];
    runtimeEnv = {
      BOX = config.networking.hostName;
      POOLS = toString config.commonty.disks.pools;
      ALERTS = url;
      CHECKS_FILE = "/run/commonty-checks.json";
      PCR_BANK = config.commonty.unlock.pcrBank;
      TUNNEL_READY = lib.optionalString config.commonty.tunnel.enable "http://${config.commonty.tunnel.metrics}/ready";
      STORAGE = lib.optionalString config.commonty.storage.enable "1";
      STORAGE_ALONE = lib.optionalString (
        config.commonty.storage.enable && config.commonty.storage.peers == [ ]
      ) "1";
      # the storing boxes the storage Worker signed for: a box with no peers
      # named in its settings is alone only while that list names no other
      STORAGE_PEERS = lib.optionalString (
        config.commonty.storage.enable && config.commonty.storage.worker != null
      ) "${config.commonty.storage.package}/bin/commonty-storage-box";
      RESTARTS = toString config.commonty.alerts.restarts;
      # the services that may be shed, and what covers each while it is down
      SHED = toString (
        pkgs.writeText "shed.json" (
          builtins.toJSON (
            lib.mapAttrs' (n: s: lib.nameValuePair "${n}.service" s.cover) config.commonty.shed
          )
        )
      );
    };
    text = builtins.readFile ../disks/unlock/lib.sh + builtins.readFile ./report.sh;
  };
in
{
  options.commonty.alerts.restarts = lib.mkOption {
    type = lib.types.ints.positive;
    default = 3;
    description = "A unit that restarts by itself this many times in an hour keeps restarting, and is reported.";
  };

  config = lib.mkIf (url != null && config.commonty.unlock.enable) {
    systemd.services =
      let
        unit = heartbeat: {
          description = "Say how this box is";
          wants = [ "network-online.target" ];
          after = [ "network-online.target" ];
          restartIfChanged = false;
          # the timer's runs send a report only when it changed or the last
          # was nine minutes ago (so at most every ten with the timer); the
          # alerts service mails a box silent for 20 minutes
          # (docs/internal/cloudflare-budget.md). Started by hand, it always
          # sends.
          environment = lib.optionalAttrs (heartbeat != null) { HEARTBEAT = toString heartbeat; };
          serviceConfig = {
            Type = "oneshot";
            # the restart counts of the last hour, and the last report sent
            StateDirectory = "commonty-report";
            # the core: last for the kernel to kill, and kept from systemd-oomd
            # (os/base/system/memory.nix)
            OOMScoreAdjust = -900;
            ManagedOOMPreference = "avoid";
            # one user of the TPM at a time
            ExecStart = "${config.commonty.tpm.run} ${lib.getExe report}";
          };
        };
      in
      {
        commonty-report = unit null;
        # a cable that comes and goes starts it often: never refused for that
        commonty-report-tick = unit 540 // { startLimitIntervalSec = 0; };
      };
    # said within moments of the mains going or coming back, not at the timer
    services.udev.extraRules = ''
      SUBSYSTEM=="power_supply", ACTION=="change", ATTR{type}=="Mains|USB*", RUN+="${config.systemd.package}/bin/systemctl start --no-block commonty-report-tick.service"
    '';
    systemd.timers.commonty-report = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        Unit = "commonty-report-tick.service";
        OnActiveSec = "1min";
        OnUnitActiveSec = "5min";
        RandomizedDelaySec = "20s";
      };
    };
  };
}
