# A box's part in members' mail (docs/design/email.md, Receiving): it takes
# the sealed messages waiting in the mail Worker's hold for the members it
# serves into their space in the box's store, then acknowledges them. It reads
# nothing: what it fetches is sealed. Off until the box stores and the fleet
# names the mail service. It serves the members of the users log whose space it
# holds; a mail-accounts secret only adds budgets (or names them, with no users
# service).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.mail;
  storage = config.commonty.storage;
  fleet = config.commonty.fleet or { };
  settings = {
    inherit (cfg) worker every;
    data = storage.dataDir;
    key_file = storage.keyFile;
    accounts_file = cfg.accountsFile;
    users = storage.usersUrl;
    users_owner = storage.usersOwner;
    admin_keys = storage.adminKeys;
  };
  file = pkgs.writeText "commonty-mail-box.json" (builtins.toJSON settings);
in
{
  imports = [ ../../base/system/memory.nix ];

  options.commonty.mail = {
    enable = lib.mkEnableOption "taking members' sealed mail from the hold";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/mail/package.nix { };
    };
    worker = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = fleet.mailUrl or null;
      description = "The mail Worker, whose hold the box fetches from.";
    };
    accountsFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The box's mail-accounts secret, only for members' mail budgets (or a box with no users service): one line per member, \"<account> <storage space> [mail budget in bytes]\", so no public file says whose mail a box takes.";
    };
    every = lib.mkOption {
      type = lib.types.ints.positive;
      default = 7200;
      description = "Seconds between rounds when the hold has not said there is mail: it wakes the box on a socket as mail comes (docs/internal/cloudflare-budget.md).";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = storage.enable;
        message = "commonty.mail keeps mail in the box's store: it needs commonty.storage";
      }
      {
        assertion = cfg.worker != null;
        message = "commonty.mail needs the mail Worker (fleet mailUrl)";
      }
      {
        assertion = cfg.accountsFile != null || storage.usersOwner != null;
        message = "commonty.mail needs the users log (usersOwner) or an accounts file, to know whose mail to take";
      }
    ];
    environment.etc."commonty-mail/box.json".source = file;
    # restarted with backoff, and shed before storage for memory
    commonty.shed.commonty-mail = {
      cover = "the mail Worker holds members' mail until a box takes it";
      restartSec = "30s";
    };
    systemd.services.commonty-mail = {
      description = "Members' sealed mail, from the hold into their storage";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      requires = [ "commonty-retention.service" ];
      after = [
        "network-online.target"
        "commonty-storage.service"
      ];
      unitConfig.RequiresMountsFor = [
        storage.dataDir
        (dirOf storage.keyFile)
      ];
      environment.COMMONTY_MAIL_BOX_CONFIG = "${file}";
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/commonty-mail-box serve";
        # the storage server's user: the store and its key are its
        User = "commonty-storage";
        Group = "commonty-storage";
        ProtectSystem = "strict";
        ProtectHome = true;
        InaccessiblePaths = [ storage.dataDir ];
        ReadOnlyPaths = [ (dirOf storage.keyFile) ];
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
