# A box's part in links for people without Commonty (docs/design/links.md): it
# answers whoever opens one, from what members' devices send it, with sealed
# pieces read from the fleet's boxes. It holds no member's key and no link's,
# and reads nothing of this box's store. It listens on 127.0.0.1 only; the way
# in from outside is a tunnel, where TLS ends. Off unless the box's facts say so.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.links;
  fleet = config.commonty.fleet or { };
  file = pkgs.writeText "commonty-links-door.json" (
    builtins.toJSON {
      inherit (cfg) boxes tunnelled;
      listen = "127.0.0.1:${toString cfg.port}";
      users_url = fleet.usersUrl or null;
      fleet = fleet.usersOwner or null;
      names_key = fleet.usersNamesKey or null;
      admins = fleet.adminKeys or [ ];
      state = "/var/lib/commonty-links";
      cache = "/var/cache/commonty-links";
      added_bytes = cfg.addedGB * 1000 * 1000 * 1000;
      cache_bytes = cfg.cacheGB * 1000 * 1000 * 1000;
      page = "${cfg.page}";
    }
  );
in
{
  options.commonty.links = {
    enable = lib.mkEnableOption "answering whoever opens a link";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/links/package.nix { };
    };
    page = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../app/links-site.nix { };
      description = "The page's files.";
    };
    boxes = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "net:[0-9a-f]{64}[?](direct|relay)=https?://.+");
      default = [ ];
      example = [ "net:<the box's storage key, 64 digits>?direct=http://192.168.1.20:7480" ];
      description = "The fleet's boxes that hold the pieces, each with where it is reached: without that the door does not start. `direct` is the house network; `relay` goes through the storage Worker and counts as its requests.";
    };
    cacheGB = lib.mkOption {
      type = lib.types.ints.between 1 1000;
      default = 20;
      description = "The most it keeps of sealed bytes read from the boxes; what was read longest ago goes first.";
    };
    addedGB = lib.mkOption {
      type = lib.types.ints.between 1 10000;
      default = 20;
      description = "The most that may wait on this box of what people added through links and no device of the owner's has fetched yet. Less waits when the disk of the state directory is short: 5 GB of it always stay free.";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7496;
    };
    tunnelled = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Visitors come through a tunnel on this box, which says their address in CF-Connecting-IP; it is counted in memory against abuse and kept nowhere.";
    };
    tunnel = lib.mkOption {
      type = lib.types.bool;
      default = lib.elem "links-tunnel-token" config.commonty.secretNames;
      defaultText = lib.literalMD "whether the box's secrets hold the links tunnel's token";
      description = "Whether this box connects to the links tunnel. Whoever holds its token can hand strangers a changed page that reads their links, so it is a secret of the fleet owner's own box and of no other.";
    };
    tunnelPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.cloudflared;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.boxes != [ ];
        message = "commonty.links needs the boxes to read the pieces from";
      }
      {
        assertion = (fleet.usersUrl or null) != null && (fleet.usersOwner or null) != null && (fleet.usersNamesKey or null) != null;
        message = "commonty.links asks the users service which links hold: the fleet needs usersUrl, usersOwner and usersNamesKey";
      }
    ];
    environment.etc."commonty-links/door.json".source = file;
    commonty.shed = {
      commonty-links.cover = "links open on another box, or not until it is back; nothing is lost";
      commonty-links-tunnel = lib.mkIf cfg.tunnel {
        cover = "links open through another box, or not until it is back";
      };
    };
    systemd.services.commonty-links = {
      description = "Links for people without Commonty, sealed bytes only";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} ${file}";
        Restart = "on-failure";
        RestartSec = 10;
        # it parses what anyone sends: a user of its own, and only what devices sent it
        DynamicUser = true;
        StateDirectory = "commonty-links";
        StateDirectoryMode = "0700";
        CacheDirectory = "commonty-links";
        CacheDirectoryMode = "0700";
        # whatever strangers do to it, the rest of the box goes on
        MemoryMax = "1G";
        MemorySwapMax = 0;
        TasksMax = 256;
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
    sops.secrets = lib.mkIf cfg.tunnel { links-tunnel-token = { }; };
    systemd.services.commonty-links-tunnel = lib.mkIf cfg.tunnel {
      description = "The links tunnel: the links site's name to this box's door";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "commonty-links.service"
      ];
      serviceConfig = {
        # its route lives at Cloudflare: the links site to http://127.0.0.1:7496
        ExecStart = "${lib.getExe cfg.tunnelPackage} tunnel --no-autoupdate --metrics 127.0.0.1:20244 run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.links-tunnel-token.path}";
        DynamicUser = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
