# A box's part in members' sites (docs/design/sites.md, On a box): it serves
# the ones their devices put in the box's store, and writes which boxes hold
# which site for the storage service's front door, the only way to it. It has
# no key and keeps only how often each site was opened. Off unless the box's
# facts name the sites' domain.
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
  # a users service on this machine (the VM tests'): its port, else null
  here = builtins.match "http://127\\.0\\.0\\.1:([0-9]+)/?" (toString (fleet.usersUrl or ""));
  file = pkgs.writeText "commonty-site-box.json" (
    builtins.toJSON (
      {
        inherit (cfg) domain every;
        inherit (storage.copies.member_sites) doors;
        kept = "/var/lib/commonty-sites/visits.json";
        owner_only = cfg.ownerOnly;
        listen = storage.copies.member_sites.local;
        data = storage.dataDir;
        users_url = fleet.usersUrl or null;
        users_owner = fleet.usersOwner or null;
        names_key = fleet.usersNamesKey or null;
        admins = fleet.adminKeys or [ ];
        control_key = fleet.controlKey or null;
      }
      // lib.optionalAttrs cfg.servers.enable { servers = cfg.servers.asked; }
    )
  );
in
{
  imports = [ ./servers.nix ];
  options.commonty.sites = {
    enable = lib.mkEnableOption "serving members' sites";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/sites/package.nix { forBox = true; };
    };
    domain = lib.mkOption {
      type = lib.types.strMatching "[a-z0-9-]+(\\.[a-z0-9-]+)+";
      default = fleet.sites.domain;
      defaultText = lib.literalExpression "config.commonty.fleet.sites.domain";
      description = "The domain sites are under: never the one Commonty's own pages are on, unless ownerOnly.";
    };
    ownerOnly = lib.mkOption {
      type = lib.types.bool;
      default = (fleet.sites or null) != null && fleet.sites.ownerOnly or false;
      defaultText = lib.literalExpression "config.commonty.fleet.sites.ownerOnly";
      description = "Only the fleet's owner has sites, on the owner's own boxes. Then, and only then, the domain may be Commonty's own.";
    };
    boxes = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = if (fleet.sites or null) != null then fleet.sites.boxes or [ ] else [ ];
      defaultText = lib.literalExpression "config.commonty.fleet.sites.boxes";
      description = "With ownerOnly, the only boxes a visitor is sent to, by storage key.";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7497;
    };
    uid = lib.mkOption {
      type = lib.types.ints.between 1 65535;
      default = 62402;
      description = "Its account's fixed number, which the firewall's rules name.";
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
        assertion =
          (fleet.usersUrl or null) != null
          && (fleet.usersOwner or null) != null
          && (fleet.usersNamesKey or null) != null;
        message = "commonty.sites needs the users service (fleet usersUrl, usersOwner and usersNamesKey) to know whose a username is";
      }
    ];
    environment.etc."commonty-sites/box.json".source = file;
    users.users.commonty-sites = {
      inherit (cfg) uid;
      isSystemUser = true;
      group = "commonty-sites";
    };
    users.groups.commonty-sites = { };
    commonty.shed.commonty-sites.cover = "the other boxes that hold each site serve it; the files stay in storage and nothing is lost";
    # strangers talk to this program: the store lets it read and nothing else,
    # though its group's socket is where others write
    systemd.services.commonty-retention.environment.COMMONTY_RETENTION_READERS = "commonty-sites";
    commonty.storage.publicAccounts = [ "commonty-sites" ];
    # Of the network it needs two things: to answer the front door, and to ask
    # the users service, over https on the internet, whose a username is (that
    # name is looked up by nscd, not by this program). Everything else its
    # account sends is refused: the box's other services, the home's devices,
    # other boxes, IPv6 whole (a home's own devices have public addresses there)
    networking.nftables.enable = true;
    networking.nftables.tables.commonty-sites = {
      family = "inet";
      content = ''
        chain output {
          type filter hook output priority filter; policy accept;
          meta skuid != ${toString cfg.uid} accept
          ct direction reply ct state established accept
          ${lib.optionalString (here != null) "ip daddr 127.0.0.1 tcp dport ${builtins.head here} accept"}
          fib daddr type != unicast reject
          meta nfproto ipv6 reject
          ip daddr { 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16,
            172.16.0.0/12, 192.0.0.0/24, 192.168.0.0/16, 198.18.0.0/15, 224.0.0.0/3 } reject
          tcp dport 443 accept
          reject
        }
      '';
    };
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
        # how often each site was opened, by day (Visits)
        StateDirectory = "commonty-sites";
        StateDirectoryMode = "0700";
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
        # past this it is stopped and started again: the box's storage and
        # its owner's own work come first
        MemoryMax = "1G";
        MemorySwapMax = 0;
        TasksMax = 256;
        LimitNOFILE = 4096;
        # hidden in /proc too
        PrivateUsers = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        # it listens where the front door asks, and nowhere else
        SocketBindDeny = "any";
        SocketBindAllow = "ipv4:tcp:${toString cfg.port}";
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
