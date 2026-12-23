# A box's part in public buckets (docs/design/buckets.md): it serves the sites
# its facts name, from the lists members' devices send it, reading the pieces
# from the fleet's boxes. It holds no member's key and reads nothing of this
# box's store. It listens on 127.0.0.1 only; the way in from outside is a
# tunnel, where TLS ends. Off unless the box's facts name sites.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.buckets;
  fleet = config.commonty.fleet or { };
  state = "/var/lib/commonty-buckets";
  file = pkgs.writeText "commonty-bucket-box.json" (
    builtins.toJSON {
      inherit (cfg) sites boxes tunnelled;
      listen = "127.0.0.1:${toString cfg.port}";
      users_url = fleet.usersUrl or null;
      fleet = fleet.usersOwner or null;
      names_key = fleet.usersNamesKey or null;
      admins = fleet.adminKeys or [ ];
      takedown_keys = cfg.takedownKeys;
      lists = state;
    }
  );
  key = lib.types.strMatching "[0-9a-f]{64}";
in
{
  options.commonty.buckets = {
    enable = lib.mkEnableOption "serving public buckets";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/buckets/package.nix { forBox = true; };
    };
    sites = lib.mkOption {
      description = "The public buckets served: the app shows each one's setting.";
      type = lib.types.listOf (
        lib.types.submodule {
          options = {
            host = lib.mkOption { type = lib.types.strMatching "[a-z0-9-]+(\\.[a-z0-9-]+)*"; };
            member = lib.mkOption { type = key; };
            account = lib.mkOption { type = key; };
            id = lib.mkOption { type = key; };
            cap = lib.mkOption {
              type = lib.types.ints.unsigned;
              default = 0;
              description = "Bytes a month, 0 for no cap.";
            };
          };
        }
      );
      default = [ ];
    };
    boxes = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "net:.+");
      default = [ ];
      description = "The fleet's boxes that hold the pieces, as the storage catalog names them.";
    };
    takedownKeys = lib.mkOption {
      type = lib.types.listOf key;
      default = [ ];
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7495;
    };
    tunnelled = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Visitors come through a tunnel on this box, which says their address in CF-Connecting-IP; it is counted in memory against abuse and kept nowhere.";
    };
    tunnel = lib.mkOption {
      type = lib.types.bool;
      default = lib.elem "buckets-tunnel-token" config.commonty.secretNames;
      defaultText = lib.literalMD "whether the box's secrets hold the buckets tunnel's token";
      description = "Whether this box connects to the buckets tunnel.";
    };
    tunnelPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.cloudflared;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.sites != [ ] && cfg.boxes != [ ];
        message = "commonty.buckets needs sites to serve and boxes to read them from";
      }
      {
        assertion = (fleet.usersUrl or null) != null && (fleet.usersOwner or null) != null && (fleet.usersNamesKey or null) != null;
        message = "commonty.buckets asks the users service what is public: the fleet needs usersUrl, usersOwner and usersNamesKey";
      }
    ];
    environment.etc."commonty-buckets/box.json".source = file;
    commonty.shed = {
      commonty-buckets.cover = "public sites are unreachable until it is back; the files stay in storage and nothing is lost";
      commonty-buckets-tunnel = lib.mkIf cfg.tunnel {
        cover = "public sites are unreachable until it is back";
      };
    };
    systemd.services.commonty-buckets = {
      description = "Public buckets, served read-only";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} ${file}";
        Restart = "on-failure";
        RestartSec = 10;
        # it parses what anyone sends: a user of its own, and only its lists
        DynamicUser = true;
        StateDirectory = "commonty-buckets";
        StateDirectoryMode = "0700";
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
    sops.secrets = lib.mkIf cfg.tunnel { buckets-tunnel-token = { }; };
    systemd.services.commonty-buckets-tunnel = lib.mkIf cfg.tunnel {
      description = "The buckets tunnel: each site's name to this box's bucket service";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "commonty-buckets.service"
      ];
      serviceConfig = {
        # its routes live at Cloudflare: each site to http://127.0.0.1:7495
        ExecStart = "${lib.getExe cfg.tunnelPackage} tunnel --no-autoupdate --metrics 127.0.0.1:20243 run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.buckets-tunnel-token.path}";
        DynamicUser = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
