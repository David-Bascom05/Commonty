# Cooperative placement agent. Repository-defined contracts are installed in
# the signed OS closure. Control messages never supply commands or credentials.
# The box joins by a code it shows on its screen (docs/design/os.md, Joining);
# nothing reaches it from outside.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.control;
  installed = cfg.settings // {
    schema = 2;
    box_name = config.networking.hostName;
    release_keys = config.commonty.fleet.releaseKeys;
    contracts = cfg.contracts;
    capabilities = lib.sort builtins.lessThan (lib.unique cfg.capabilities);
    architecture = pkgs.stdenv.hostPlatform.parsed.cpu.name;
  };
  settings = pkgs.writeText "commonty-control.json" (builtins.toJSON installed);
  contracts = pkgs.writeText "commonty-control-contracts.json" (builtins.toJSON cfg.contracts);
  has = adapter: builtins.any (c: c.adapter == adapter) cfg.contracts;
  unit =
    adapter:
    {
      PublicGit = "commonty-git";
      Storage = "commonty-storage";
      SealedMail = "commonty-mail";
    }
    .${adapter};
  continuous = builtins.filter (c: c.adapter != "Ci") cfg.contracts;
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
    contracts = lib.mkOption {
      type = lib.types.listOf lib.types.attrs;
      default = [ ];
      description = "Repository-defined v2 service contracts bound by the signed release descriptor.";
    };
    capabilities = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Installed image/device capability catalog, authenticated by the signed OS release.";
    };
    tunnelTokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Token for this box's dedicated Cloudflare tunnel; never a fleet management API token.";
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
        assertion = cfg.contracts != [ ];
        message = "Control requires at least one repository-defined installed service contract.";
      }
      {
        assertion = !has "PublicGit" || config.commonty.git.enable;
        message = "The PublicGit control adapter requires the installed Git service.";
      }
      {
        assertion = !has "Storage" || config.commonty.storage.enable;
        message = "The Storage control adapter requires the installed storage service.";
      }
      {
        assertion = !has "SealedMail" || config.commonty.mail.enable;
        message = "The SealedMail control adapter requires the installed mail service.";
      }
      {
        assertion = !config.commonty.git.tunnel;
        message = "The control adapter cannot use Git's legacy shared fleet tunnel token; use per-box Cloudflare routing.";
      }
    ];
    environment.etc."commonty-control/config.json".source = settings;
    environment.etc."commonty-control/contracts.json".source = contracts;
    # the code to add this box, on the console's login screen
    environment.etc."issue.d/commonty-pair.issue".source = "/run/commonty-control/pair.issue";
    systemd.paths.commonty-control-screen = {
      wantedBy = [ "multi-user.target" ];
      pathConfig.PathChanged = "/run/commonty-control/pair.issue";
    };
    systemd.tmpfiles.rules = [ "d ${cfg.stateDir} 0700 root root -" ];
    systemd.services = lib.mkMerge [
      (builtins.listToAttrs (
        map (c: {
          name = unit c.adapter;
          value = {
            # Storage and mail are essential: they start at boot whatever the
            # agent does. Git waits for its placement.
            wantedBy = lib.mkIf (c.adapter == "PublicGit") (lib.mkForce [ ]);
            serviceConfig = {
              MemoryMax = c.resources.memory_bytes;
              CPUQuota = "${toString ((c.resources.cpu_millis + 9) / 10)}%";
              TemporaryFileSystem = lib.optional (
                c.resources.scratch_bytes > 0
              ) "/tmp:size=${toString c.resources.scratch_bytes},mode=1777";
            };
          };
        }) continuous
      ))
      {
        commonty-control-screen = {
          description = "Show the code to add this box";
          serviceConfig = {
            Type = "oneshot";
            ExecStart = "${pkgs.util-linux}/bin/agetty --reload";
          };
        };
        commonty-control = {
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
            RuntimeDirectory = "commonty-control";
            RuntimeDirectoryPreserve = true;
            # Journal initialization is an explicit authenticated provisioning step.
            # Losing it must not silently reset replay protection on service restart.
            ExecStart = "${lib.getExe cfg.package} run ${settings} ${cfg.stateDir}/journal.json %d/box-key";
            LoadCredential = [ "box-key:${cfg.keyFile}" ];
            Restart = "on-failure";
            RestartSec = 30;
            UMask = "0077";
            ProtectSystem = "strict";
            ProtectHome = true;
            ReadWritePaths = [
              cfg.stateDir
            ]
            ++ lib.optionals (has "Ci") [
              (lib.attrByPath [ "commonty" "ci" "stateDir" ] "/var/lib/commonty-ci" config)
              (lib.attrByPath [ "commonty" "ci" "privateDir" ] "/var/lib/commonty-ci-private" config)
              "/run/commonty-ci"
            ];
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
        commonty-control-tunnel = lib.mkIf (cfg.tunnelTokenFile != null) {
          description = "Per-box service transport to Cloudflare";
          wantedBy = [ "multi-user.target" ];
          after = [ "network-online.target" ];
          wants = [ "network-online.target" ];
          serviceConfig = {
            ExecStart = "${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate run --token-file %d/tunnel-token";
            LoadCredential = [ "tunnel-token:${cfg.tunnelTokenFile}" ];
            DynamicUser = true;
            Restart = "always";
            RestartSec = 10;
            ProtectSystem = "strict";
            ProtectHome = true;
            PrivateTmp = true;
            NoNewPrivileges = true;
            CapabilityBoundingSet = "";
          };
        };
      }
    ];
  };
}
