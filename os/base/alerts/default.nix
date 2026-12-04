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
      pkgs.jq
      pkgs.openssl
      pkgs.tpm2-tools
      config.boot.zfs.package
      config.systemd.package
    ];
    runtimeEnv = {
      BOX = config.networking.hostName;
      ALERTS = url;
      PCR_BANK = config.commonty.unlock.pcrBank;
    };
    text = builtins.readFile ../disks/unlock/lib.sh + builtins.readFile ./report.sh;
  };
in
{
  config = lib.mkIf (url != null && config.commonty.unlock.enable) {
    systemd.services.commonty-report = {
      description = "Say how this box is";
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      restartIfChanged = false;
      serviceConfig = {
        Type = "oneshot";
        # one user of the TPM at a time
        ExecStart = "${pkgs.util-linux}/bin/flock /run/commonty-tpm.lock ${lib.getExe report}";
      };
    };
    systemd.timers.commonty-report = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = "1min";
        OnUnitActiveSec = "5min";
        RandomizedDelaySec = "20s";
      };
    };
  };
}
