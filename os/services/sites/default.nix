# A box's part in members' sites (docs/design/sites.md, On a box): it serves
# the ones their devices put in the box's store, and writes which boxes hold
# which site for the storage service's front door, the only way to it. It has
# no key and keeps nothing. Off unless the box's facts name the sites' domain.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.sites;
  storage = config.commonty.storage;
  fleet = config.commonty.fleet or { };
  run = "/run/commonty-sites";
  file = pkgs.writeText "commonty-site-box.json" (
    builtins.toJSON {
      inherit (cfg) domain every;
      inherit (storage.copies.member_sites) doors;
      listen = storage.copies.member_sites.local;
      data = storage.dataDir;
      users_url = fleet.usersUrl or null;
      users_owner = fleet.usersOwner or null;
      names_key = fleet.usersNamesKey or null;
      admins = fleet.adminKeys or [ ];
      takedown_keys = cfg.takedownKeys;
    }
  );
in
{
  options.commonty.sites = {
    enable = lib.mkEnableOption "serving members' sites";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/sites/package.nix { forBox = true; };
    };
    domain = lib.mkOption {
      type = lib.types.strMatching "[a-z0-9-]+(\\.[a-z0-9-]+)+";
      description = "The domain sites are under, never the one Commonty's own pages are on.";
    };
    takedownKeys = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "[0-9a-f]{64}");
      default = [ ];
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7497;
    };
    every = lib.mkOption {
      type = lib.types.ints.positive;
      default = 5;
      description = "Seconds between looks at the store.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = storage.enable && storage.copies != null;
        message = "commonty.sites serves what members put in the box's store, through its front door: it needs commonty.storage with copies";
      }
      {
        assertion = (fleet.usersUrl or null) != null && (fleet.usersOwner or null) != null && (fleet.usersNamesKey or null) != null;
        message = "commonty.sites needs the users service (fleet usersUrl, usersOwner and usersNamesKey) to know whose a username is";
      }
    ];
    environment.etc."commonty-sites/box.json".source = file;
    users.users.commonty-sites = {
      isSystemUser = true;
      group = "commonty-sites";
    };
    users.groups.commonty-sites = { };
    commonty.shed.commonty-sites.cover = "the other boxes that hold each site serve it; the files stay in storage and nothing is lost";
    # strangers talk to this program: the store lets it read and nothing else,
    # though its group's socket is where others write
    systemd.services.commonty-retention.environment.COMMONTY_RETENTION_READERS = "commonty-sites";
    systemd.services.commonty-sites = {
      description = "Members' sites, served read-only";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      requires = [ "commonty-retention.service" ];
      after = [
        "network-online.target"
        "commonty-retention.service"
      ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} ${file}";
        User = "commonty-sites";
        Group = "commonty-sites";
        # for the retention socket, which it reads the store through
        SupplementaryGroups = [ "commonty-storage" ];
        # the front door goes on by the last word while this restarts
        RuntimeDirectory = baseNameOf run;
        RuntimeDirectoryMode = "0755";
        RuntimeDirectoryPreserve = "restart";
        ProtectSystem = "strict";
        ProtectHome = true;
        InaccessiblePaths = [
          storage.dataDir
          "-${dirOf storage.keyFile}"
          "-/run/commonty-feed"
          "-/run/secrets"
          "-/run/secrets.d"
        ]
        ++ lib.optional (storage.networkAttach != null) "-${dirOf storage.networkAttach}";
        # hidden in /proc too
        PrivateUsers = true;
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
  };
}
