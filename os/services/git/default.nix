# A box's part in git (docs/design/git.md): it serves the public repositories
# owners' devices put in their spaces of its store, read-only, to anyone:
# cloning over smart HTTP, the pages' API and search, on 127.0.0.1 only. The
# way in from outside is the control Worker, which sends git.<domain> to the
# boxes it placed git on, each through its own tunnel (docs/design/git.md,
# The way in). Off until the box stores and the fleet names the git site.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.git;
  storage = config.commonty.storage;
  fleet = config.commonty.fleet or { };
  settings = {
    inherit (cfg) every;
    data = storage.dataDir;
    state = cfg.stateDir;
    listen = "${cfg.address}:${toString cfg.port}";
    public_url = cfg.publicUrl;
    users_url = cfg.usersUrl;
    users_owner = fleet.usersOwner or null;
    control_key = fleet.controlKey or null;
    admin_keys = fleet.adminKeys or [ ];
    names_file = cfg.namesFile;
    site = cfg.site;
  };
  file = pkgs.writeText "commonty-git-box.json" (builtins.toJSON settings);
  # as root, before the service: its files are moved, never copied, so none is
  # left where it no longer takes away what goes private. A box that goes back a
  # release makes them again from the store, as a new box does; what it made is
  # taken away here when it comes forward. No link is followed
  move = pkgs.writeShellScript "commonty-git-move" ''
    set -eu
    export PATH=${lib.makeBinPath [ pkgs.coreutils pkgs.systemd ]}
    to=${lib.escapeShellArg cfg.stateDir}
    ${lib.optionalString (cfg.movedFrom != null) ''
      from=${lib.escapeShellArg cfg.movedFrom}
      if [ ! -e "$to" ] && [ -d "$from" ] && [ ! -L "$from" ]; then
        chown -hR commonty-git:commonty-git "$from"
        mv -T "$from" "$to"
      fi
      systemd-tmpfiles --remove ${pkgs.writeText "commonty-git-moved.conf" "R ${cfg.movedFrom}\n"}
    ''}
    install -d -o commonty-git -g commonty-git -m 0700 "$to"
  '';
in
{
  options.commonty.git = {
    enable = lib.mkEnableOption "serving public git repositories";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/git/package.nix { forBox = true; };
    };
    publicUrl = lib.mkOption {
      type = lib.types.str;
      default = fleet.gitUrl or "https://git.commonty.org";
      description = "Where the site is: clone addresses start with it.";
    };
    usersUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = fleet.usersUrl or null;
      description = "The users service, whose names log says whose a username is.";
    };
    namesFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Tests only: \"username owner-key\" lines instead of the names log.";
    };
    site = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = pkgs.callPackage ../../../app/git-site.nix { };
      description = "The site's page and files (packages.git-site): site/git.html answers every page address, the rest is served under /_/. null: the API and cloning only.";
    };
    address = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7490;
    };
    stateDir = lib.mkOption {
      type = lib.types.str;
      default = "/data/git-served";
      description = "Records kept, the repositories git serves, the search index: on the encrypted data dataset.";
    };
    movedFrom = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = "/data/git";
      description = "Where they were before the service had a user of its own: moved from there, and nothing left.";
    };
    every = lib.mkOption {
      type = lib.types.ints.positive;
      default = 30;
      description = "Seconds between looks at the store.";
    };
    tunnel = lib.mkOption {
      type = lib.types.bool;
      default = lib.elem "git-tunnel-token" config.commonty.secretNames;
      defaultText = lib.literalMD "whether the box's secrets hold the git tunnel's token";
      description = "Whether this box connects to the fleet's git tunnel.";
    };
    tunnelPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.cloudflared;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = storage.enable;
        message = "commonty.git serves what owners put in the box's store: it needs commonty.storage";
      }
      {
        assertion = cfg.namesFile != null || (cfg.usersUrl != null && (fleet.usersOwner or null) != null);
        message = "commonty.git needs the users service (fleet usersUrl and usersOwner) to know whose a username is";
      }
    ];
    environment.etc."commonty-git/box.json".source = file;
    users.users.commonty-git = {
      isSystemUser = true;
      group = "commonty-git";
    };
    users.groups.commonty-git = { };
    # it serves strangers from the store and never writes there
    commonty.storage.readers = [ "commonty-git" ];
    # before the service, whose view of the disk needs the folder there
    systemd.services.commonty-git-files = {
      description = "The git service's files, under its own user";
      after = [ "systemd-tmpfiles-setup.service" ];
      unitConfig.RequiresMountsFor = [ (dirOf cfg.stateDir) ] ++ lib.optional (cfg.movedFrom != null) cfg.movedFrom;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = move;
      };
    };
    # restarted with backoff, and shed before storage for memory
    commonty.shed = {
      commonty-git.cover = "the other boxes serve the public repositories, and private ones live in storage, so nothing is lost";
      commonty-git-tunnel = lib.mkIf cfg.tunnel {
        cover = "the other boxes' connectors carry the git site";
      };
    };
    systemd.services.commonty-git = {
      description = "Public git repositories, served read-only";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      requires = [ "commonty-retention.service" "commonty-git-files.service" ];
      after = [
        "network-online.target"
        "commonty-storage.service"
        "commonty-git-files.service"
      ];
      unitConfig.RequiresMountsFor = [
        storage.dataDir
        cfg.stateDir
      ];
      environment.COMMONTY_GIT_BOX_CONFIG = "${file}";
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} serve";
        User = "commonty-git";
        Group = "commonty-git";
        # for the retention socket, which it reads the store through
        SupplementaryGroups = [ "commonty-storage" ];
        ProtectSystem = "strict";
        ProtectHome = true;
        # only what it serves: the store is read through the retention socket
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
        SystemCallArchitectures = "native";
        CapabilityBoundingSet = "";
      };
    };
    sops.secrets = lib.mkIf cfg.tunnel { git-tunnel-token = { }; };
    systemd.services.commonty-git-tunnel = lib.mkIf cfg.tunnel {
      description = "The fleet's git tunnel: git.<domain> to this box's git service";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "commonty-git.service"
      ];
      serviceConfig = {
        # its routes live at Cloudflare: git.<domain> to http://127.0.0.1:7490
        ExecStart = "${lib.getExe cfg.tunnelPackage} tunnel --no-autoupdate --metrics 127.0.0.1:20242 run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.git-tunnel-token.path}";
        DynamicUser = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
