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
  # each tunnel program's account, its fixed number, and all of this box it
  # hands visitors on to (fence.nix)
  fence = import ./fence.nix { inherit lib pkgs; };
  fenced =
    lib.optionalAttrs (config.commonty.sites.enable or false) {
      # the front door's way in for sites, and nothing else (os/services/storage)
      commonty-sites-tunnel = { uid = 62403; ports = [ 7498 ]; };
    }
    // lib.optionalAttrs (cfg.tunnelTokenFile != null) {
      # what the controller sends a joined box's name to: the front door, or
      # Git's own door on a box without one (enrollment.rs, tunnel_port)
      commonty-control-tunnel = { uid = 62404; ports = [ 7490 7495 ]; };
    };
  copiesFile =
    if (config.commonty.storage.enable or false) && config.commonty.storage.copies != null then
      "${dirOf config.commonty.storage.keyFile}/fleet-copies.json"
    else
      "";
  installed = {
    fleet = config.commonty.fleet.usersOwner;
    controller_key = config.commonty.fleet.controlKey;
    controller_epoch = config.commonty.fleet.controlEpoch;
    endpoint = config.commonty.fleet.controlUrl;
    service_domain = if config.commonty.fleet.sshDomain == null then "" else config.commonty.fleet.sshDomain;
    # private jobs come through the box's store (docs/design/ci.md)
    storage_dir = if config.commonty.storage.enable or false then config.commonty.storage.dataDir else "";
    # which fleet services the boxes placed here: storage writes it
    # (commonty_storage_net::copies), the agent starts and stops them
    copies_file = copiesFile;
    box_id = cfg.boxId;
    box_epoch = cfg.boxEpoch;
    inherit (cfg) capacity headroom;
  } // cfg.settings // {
    schema = 2;
    box_name = config.networking.hostName;
    # people's keys only: CI's are taken only with build provenance
    release_keys = lib.filter (
      k:
      !(lib.elem (lib.concatStringsSep " " (lib.take 2 (lib.splitString " " k))) (
        map (c: lib.concatStringsSep " " (lib.take 2 (lib.splitString " " c))) (
          if config.commonty.fleet.releaseProvenance == null then [ ] else config.commonty.fleet.releaseProvenance.keys
        )
      ))
    ) config.commonty.fleet.releaseKeys;
    provenance = config.commonty.fleet.releaseProvenance;
    contracts = cfg.contracts;
    capabilities = lib.sort builtins.lessThan (lib.unique cfg.capabilities);
    architecture = pkgs.stdenv.hostPlatform.parsed.cpu.name;
  };
  settings = pkgs.writeText "commonty-control.json" (builtins.toJSON installed);
  contracts = pkgs.writeText "commonty-control-contracts.json" (builtins.toJSON cfg.contracts);
  has = adapter: builtins.any (c: c.adapter == adapter) cfg.contracts;
  # the box runs CI jobs: public ones it is placed, or private ones its
  # owner sends (docs/design/ci.md)
  ciOn = has "Ci" || (config.commonty.ci.enable or false);
  jobCaps = (config.commonty.storage.enable or false) || ciOn;
  unit =
    adapter:
    {
      PublicGit = "commonty-git";
      Storage = "commonty-storage";
      SealedMail = "commonty-mail";
    }
    .${adapter};
  continuous = builtins.filter (c: c.adapter != "Ci") cfg.contracts;
  # what each installed service asks for, bound to this release by its
  # descriptor (service_contracts): estimates placement reserves, never caps
  contract = id: adapter: extra: {
    schema = 2;
    inherit id adapter;
    architectures = [
      "x86_64"
      "aarch64"
    ];
    capabilities = [ ];
    dependencies = [ ];
    checkpoint_format = null;
    state_format = 1;
    compatible_state = [ ];
    required_features = [ ];
    safe_overlap = true;
    effect = "Idempotent";
  } // extra;
  resources = cpu: memory: {
    cpu_millis = cpu;
    memory_bytes = memory;
    scratch_bytes = 0;
    named = [ ];
  };
  mib = 1024 * 1024;
  installedContracts =
    lib.optional config.commonty.git.enable (
      contract 1 "PublicGit" {
        mode = "Replicated";
        resources = resources 500 (512 * mib);
        data = "PublicVerified";
        verifier = "ContentDigest";
        scaling = {
          minimum = 1;
          maximum = 8;
          demand_per_instance = 6000;
          trusted_ingress = true;
        };
        # 200 once the box has looked through its store
        readiness = {
          path = "/api/v1/health";
          digest = null;
          needs_data = false;
        };
      }
    )
    ++ lib.optional config.commonty.storage.enable (
      contract 2 "Storage" {
        mode = "PerBox";
        resources = resources 500 (1024 * mib);
        data = "Sealed";
        verifier = "OwnerSignature";
        scaling = {
          minimum = 1;
          maximum = 64;
          demand_per_instance = 0;
          trusted_ingress = false;
        };
        readiness = {
          path = "/";
          digest = null;
          needs_data = false;
        };
        safe_overlap = false;
      }
    )
    ++ lib.optional config.commonty.mail.enable (
      # placed by the boxes (commonty_storage_net::copies): two fetchers on different homes where it
      # can, one when there is only one box; fetchers overlap safely (a take
      # is kept before it is acknowledged, an acknowledgement is idempotent,
      # the hold drops a message only once two boxes keep it)
      contract 3 "SealedMail" {
        mode = "Replicated";
        resources = resources 200 (256 * mib);
        data = "Sealed";
        verifier = "DurableMailReceipt";
        scaling = {
          minimum = 1;
          maximum = 4;
          demand_per_instance = 0;
          trusted_ingress = false;
        };
        readiness = {
          path = "/";
          digest = null;
          needs_data = false;
        };
        safe_overlap = true;
      }
    );
  agent = lib.getExe cfg.package;
  journal = "${cfg.stateDir}/journal.json";
  # public CI jobs the controller places (docs/design/ci.md, Carrying a
  # public job): a job may take at most what the box gives CI
  ciContract = lib.optional (config.commonty.ci.enable or false) (
    contract 4 "Ci" {
      mode = "Job";
      resources = {
        cpu_millis = config.commonty.ci.installed.maximum_cpu_millis or 1000;
        memory_bytes = config.commonty.ci.installed.maximum_memory_bytes or (1024 * mib);
        scratch_bytes = config.commonty.ci.installed.maximum_scratch_bytes or 0;
        named = [ ];
      };
      data = "PublicVerified";
      verifier = "CiManifest";
      scaling = {
        minimum = 1;
        maximum = 4;
        demand_per_instance = 100;
        trusted_ingress = true;
      };
      readiness = {
        path = "/";
        digest = null;
        needs_data = false;
      };
      effect = "Pure";
      required_features = [ "sandbox-no-network-v1" ];
    }
  );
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
      default = installedContracts ++ ciContract;
      defaultText = lib.literalMD "a contract for each of git, storage and mail the box runs";
      description = "Repository-defined v2 service contracts bound by the signed release descriptor.";
    };
    capabilities = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Installed image/device capability catalog, authenticated by the signed OS release.";
    };
    tunnelTokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = "${cfg.stateDir}/tunnel-token";
      defaultText = lib.literalMD "`tunnel-token` beside the journal, written by the agent once the controller made the box's tunnel (joined boxes only)";
      description = "Token for this box's dedicated Cloudflare tunnel; never a fleet management API token.";
    };
    keyFile = lib.mkOption {
      type = lib.types.str;
      default = "${cfg.stateDir}/box-key";
      description = "The box's own control key (an Ed25519 seed), made by the agent's init on first start.";
    };
    boxId = lib.mkOption {
      type = lib.types.ints.positive;
      description = "The box's number in the controller: fixed for the box, unique in the fleet.";
    };
    boxEpoch = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
      description = "The box's incarnation: raised by an admin when the box starts over (a lost journal).";
    };
    capacity = lib.mkOption {
      type = lib.types.attrs;
      description = "What the box has for placed work: cpu_millis, memory_bytes, scratch_bytes.";
    };
    headroom = lib.mkOption {
      type = lib.types.attrs;
      default = resources 1000 (2048 * mib);
      description = "Kept back from placement for the OS and its essential services.";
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
    # this release starts what the boxes placed here by itself: the box says
    # so in its signed release, and only then does the controller let go of
    # its own placement here (scheduler.rs, PLACES_COPIES)
    commonty.control.capabilities = lib.mkIf (copiesFile != "") (
      [ "copies:boxes" ]
      # its front door knows the sites' domain: it may be given the key of
      # their tunnel (doors.rs, DOOR)
      ++ lib.optional (config.commonty.sites.enable or false) "sites:door"
    );
    environment.etc."commonty-control/config.json".source = settings;
    environment.etc."commonty-control/contracts.json".source = contracts;
    # the code to add this box, on the console's login screen
    users.users = lib.mapAttrs (name: t: { inherit (t) uid; isSystemUser = true; group = name; }) fenced;
    users.groups = lib.mapAttrs (_: _: { }) fenced;
    networking.nftables = lib.mkIf (fenced != { }) {
      enable = true;
      tables = lib.mapAttrs (_: fence.rules) fenced;
    };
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
            # Storage runs on every box and starts at boot whatever the agent
            # does. Git and mail wait for their placement.
            wantedBy = lib.mkIf (c.adapter != "Storage") (lib.mkForce [ ]);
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
        # The first start makes the box's key and its journal, once: a
        # journal lost later is not made again (its replay floor would go
        # back), so the box stays out until an admin gives it a new epoch
        commonty-control-init = {
          description = "Make this box's control key and journal";
          unitConfig.RequiresMountsFor = [ cfg.stateDir ];
          after = [ "systemd-tmpfiles-setup.service" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            UMask = "0077";
          };
          script = ''
            if [ -e ${journal} ]; then exit 0; fi
            if [ -e ${cfg.stateDir}/initialized ]; then
              echo "the control journal is gone: this box needs a new epoch" >&2
              exit 1
            fi
            ${agent} init ${settings} ${journal} ${cfg.keyFile}
            touch ${cfg.stateDir}/initialized
          '';
        };
        commonty-control = {
          description = "Commonty cooperative placement agent";
          wantedBy = [ "multi-user.target" ];
          requires = [ "commonty-control-init.service" ];
          after = [
            "network-online.target"
            "systemd-tmpfiles-setup.service"
            "commonty-control-init.service"
          ];
          wants = [ "network-online.target" ];
          unitConfig.RequiresMountsFor = [ cfg.stateDir ];
          path = [ pkgs.systemd ];
          # a public job's source, bundled from the store by the box's scan
          # of signed tips (docs/design/ci.md, Carrying a public job)
          environment = lib.optionalAttrs ciOn {
            COMMONTY_GIT_BOX = lib.getExe (
              lib.attrByPath [ "commonty" "git" "package" ] (pkgs.callPackage ../../../core/git/package.nix { forBox = true; }) config
            );
          };
          serviceConfig = {
            RuntimeDirectory = "commonty-control";
            RuntimeDirectoryPreserve = true;
            ExecStart = "${agent} run ${settings} ${journal} %d/box-key";
            LoadCredential = [ "box-key:${cfg.keyFile}" ];
            Restart = "on-failure";
            RestartSec = 30;
            UMask = "0077";
            ProtectSystem = "strict";
            ProtectHome = true;
            ReadWritePaths = [
              cfg.stateDir
              # the install stick's claim ticket, removed once the box is claimed
              "-/var/lib/commonty-claim"
            ]
            ++ lib.optional (config.commonty.storage.enable or false) config.commonty.storage.dataDir
            ++ lib.optionals ciOn [
              (lib.attrByPath [ "commonty" "ci" "stateDir" ] "/var/lib/commonty-ci" config)
              (lib.attrByPath [ "commonty" "ci" "privateDir" ] "/var/lib/commonty-ci-private" config)
              (lib.attrByPath [ "commonty" "ci" "images" "installedDir" ] "/var/lib/commonty-ci-installed" config)
              "/run/commonty-ci"
            ];
            # the storage box's live change feed socket (/run/commonty-feed,
            # its group's): CI job states and owner events are told there
            SupplementaryGroups = lib.optional (config.commonty.storage.enable or false) "commonty-storage"
              # the controller's orders for this box's computers, handed to
              # the compute service, which checks each (os/services/compute)
              ++ lib.optional (config.commonty.compute.enable or false) "commonty-compute-orders";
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
            # the box's store belongs to the storage service's user and the CI
            # spool to the CI user: private jobs' sealed objects are read from
            # the one, staged into the other, and results handed back
            # (tests/ci/private-ci-vm runs the agent under these same limits)
            CapabilityBoundingSet = lib.optionals jobCaps [
              "CAP_DAC_OVERRIDE"
              "CAP_CHOWN"
            ];
            AmbientCapabilities = lib.optionals jobCaps [
              "CAP_DAC_OVERRIDE"
              "CAP_CHOWN"
            ];
          };
        };
        # one for each tunnel of members' sites this box is a door of: the
        # agent keeps the keys and starts and stops them (agent, doors.rs)
        "commonty-sites-tunnel@" = lib.mkIf (config.commonty.sites.enable or false) {
          description = "Visitors of members' sites, tunnel %i";
          after = [ "network-online.target" ];
          wants = [ "network-online.target" ];
          unitConfig.ConditionPathExists = "${cfg.stateDir}/sites-doors/%i";
          serviceConfig = fence.service // {
            ExecStart = "${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate run --token-file %d/key";
            User = "commonty-sites-tunnel";
            LoadCredential = [ "key:${cfg.stateDir}/sites-doors/%i" ];
            Restart = "always";
            RestartSec = 10;
            ProtectSystem = "strict";
            ProtectHome = true;
            PrivateTmp = true;
            NoNewPrivileges = true;
            CapabilityBoundingSet = "";
          };
        };
        commonty-control-tunnel = lib.mkIf (cfg.tunnelTokenFile != null) {
          description = "Per-box service transport to Cloudflare";
          wantedBy = [ "multi-user.target" ];
          after = [ "network-online.target" ];
          # a pinned box has the admin's tunnel and never gets this token
          unitConfig.ConditionPathExists = cfg.tunnelTokenFile;
          wants = [ "network-online.target" ];
          serviceConfig = fence.service // {
            ExecStart = "${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate run --token-file %d/tunnel-token";
            User = "commonty-control-tunnel";
            LoadCredential = [ "tunnel-token:${cfg.tunnelTokenFile}" ];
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
