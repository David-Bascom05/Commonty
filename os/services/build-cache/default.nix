# A box keeping a bucket of its own for files that can be made again, CI's
# build cache (docs/design/build-cache.md): plain files under
# /var/lib/commonty-cache, written with a limited key made on the box, read by
# anyone when the bucket is open. Nothing of it is in Commonty's storage. It
# listens on 127.0.0.1 only; the way in from outside is a tunnel, where TLS
# ends. Off unless the box's facts ask.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.buildCache;
  state = "/var/lib/commonty-cache";
  user = "commonty-cache";
in
{
  options.commonty.buildCache = {
    enable = lib.mkEnableOption "keeping a build cache";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/buckets/package.nix { forCache = true; };
    };
    bucket = lib.mkOption {
      type = lib.types.strMatching "[a-z0-9]([a-z0-9-]*[a-z0-9])?";
      default = "ci-cache";
      description = "The bucket anyone may read one file of by name.";
    };
    monthBytes = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 500 * 1000 * 1000 * 1000;
      description = "Bytes sent to readers without a key in a month, 0 for no cap.";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7496;
    };
    tunnel = lib.mkOption {
      type = lib.types.bool;
      default = lib.elem "cache-tunnel-token" config.commonty.secretNames;
      defaultText = lib.literalMD "whether the box's secrets hold the cache tunnel's token";
      description = "Whether this box connects to the cache's tunnel.";
    };
    tunnelPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.cloudflared;
    };
  };

  config = lib.mkIf cfg.enable {
    # a user of its own that lasts, so the key can be made as it:
    #   sudo -u commonty-cache commonty-s3-box key /var/lib/commonty-cache ci-cache ci 365 10737418240
    users.users.${user} = {
      isSystemUser = true;
      group = user;
    };
    users.groups.${user} = { };
    environment.systemPackages = [ cfg.package ];
    commonty.shed = {
      commonty-cache.cover = "CI takes GitHub's copy of what the cache holds";
      commonty-cache-tunnel = lib.mkIf cfg.tunnel {
        cover = "CI takes GitHub's copy of what the cache holds";
      };
    };
    systemd.services.commonty-cache = {
      description = "The build cache's bucket";
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} serve ${state} ${toString cfg.port} ${cfg.bucket} ${toString cfg.monthBytes}";
        Restart = "on-failure";
        RestartSec = 10;
        User = user;
        Group = user;
        StateDirectory = "commonty-cache";
        StateDirectoryMode = "0700";
        UMask = "0077";
        ProtectSystem = "strict";
        ProtectHome = true;
        InaccessiblePaths = [ "-/data" ];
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
        SystemCallArchitectures = "native";
        CapabilityBoundingSet = "";
      };
    };
    sops.secrets = lib.mkIf cfg.tunnel { cache-tunnel-token = { }; };
    systemd.services.commonty-cache-tunnel = lib.mkIf cfg.tunnel {
      description = "The build cache's tunnel";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "commonty-cache.service"
      ];
      serviceConfig = {
        # its route lives at Cloudflare: the cache's name to http://127.0.0.1:7496
        ExecStart = "${lib.getExe cfg.tunnelPackage} tunnel --no-autoupdate --metrics 127.0.0.1:20244 run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.cache-tunnel-token.path}";
        DynamicUser = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
