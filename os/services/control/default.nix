# Cooperative placement agent. Installed release configuration pins the only
# available service contract; control messages never supply commands or keys.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.control;
  settings = pkgs.writeText "commonty-control.json" (builtins.toJSON cfg.settings);
in
{
  options.commonty.control = {
    enable = lib.mkEnableOption "the outbound Cloudflare placement agent";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/control/package.nix { };
    };
    settings = lib.mkOption {
      type = lib.types.attrs;
      default = { };
      description = "Authenticated installed fleet/box/controller pins and repo release contracts. No credentials.";
    };
    keyFile = lib.mkOption {
      type = lib.types.str;
      description = "Dedicated box signing seed file, supplied through systemd credentials.";
    };
    stateDir = lib.mkOption {
      type = lib.types.str;
      default = "/data/control";
    };
  };
  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = config.commonty.git.enable;
        message = "The first control adapter requires the installed public Git service.";
      }
      {
        assertion = !config.commonty.git.tunnel;
        message = "The control adapter cannot use Git's legacy shared fleet tunnel token; use per-box Cloudflare routing.";
      }
    ];
    # The agent takes responsibility for starting Git. It recovers the last
    # durable plan before contacting Cloudflare, including during outages.
    systemd.services.commonty-git.wantedBy = lib.mkForce [ ];
    environment.etc."commonty-control/config.json".source = settings;
    systemd.tmpfiles.rules = [ "d ${cfg.stateDir} 0700 root root -" ];
    systemd.services.commonty-control = {
      description = "Commonty cooperative placement agent";
      wantedBy = [ "multi-user.target" ];
      after = [
        "network-online.target"
        "systemd-tmpfiles-setup.service"
      ];
      wants = [ "network-online.target" ];
      unitConfig.RequiresMountsFor = [ cfg.stateDir ];
      path = [ pkgs.systemd ];
      serviceConfig = {
        # Journal initialization is an explicit authenticated provisioning step.
        # Losing it must not silently reset replay protection on service restart.
        ExecStart = "${lib.getExe cfg.package} run ${settings} ${cfg.stateDir}/journal.json %d/box-key";
        LoadCredential = [ "box-key:${cfg.keyFile}" ];
        Restart = "on-failure";
        RestartSec = 30;
        UMask = "0077";
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadWritePaths = [ cfg.stateDir ];
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
        ];
        RestrictNamespaces = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        CapabilityBoundingSet = "";
      };
    };
  };
}
