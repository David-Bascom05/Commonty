# A box's share of members' storage (docs/design/storage.md): the piece
# server over a directory of the encrypted data dataset, its relay leg and its
# repair round. It serves every current member of the users log, and the
# owners its own secrets list besides.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.storage;
  fleet = config.commonty.fleet or { };
  peer = lib.types.submodule {
    options = {
      key = lib.mkOption {
        type = lib.types.strMatching "[0-9a-f]{64}";
        description = "The other box's storage key (commonty-storage-box key).";
      };
      region = lib.mkOption {
        type = lib.types.str;
        default = "unknown";
        description = "Offline and tests only: with the storage Worker, the region and home it signs count, never these.";
      };
      home = lib.mkOption {
        type = lib.types.str;
        default = "unknown";
        description = "Offline and tests only, as region.";
      };
      name = lib.mkOption { type = lib.types.str; };
      addrs = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [ ];
        description = "Addresses on a network both boxes share, tried before the relay.";
      };
    };
  };
  settings = {
    inherit (cfg)
      region
      home
      name
      peers
      checkers
      relay
      worker
      via
      transport
      ;
    convert_socket = cfg.convertSocket;
    owners_file = cfg.ownersFile;
    relay_listen =
      if cfg.transportRelay.url == null then null else "127.0.0.1:${toString cfg.transportRelay.port}";
    relay_url = cfg.transportRelay.url;
    relay_public = cfg.publicRelay.enable && cfg.transport;
    relay_address = cfg.publicRelay.address;
    relay_check_every = cfg.publicRelay.checkEvery;
    listen = "${cfg.address}:${toString cfg.port}";
    data = cfg.dataDir;
    disks = cfg.diskDirs;
    disk_states = cfg.diskStates;
    key_file = cfg.keyFile;
    worker_key = cfg.workerKey;
    repair_every = cfg.repairEvery;
    repair_rate = cfg.repairRate;
    public_index = cfg.publicIndex;
    public_every = cfg.publicEvery;
    public_rate = cfg.publicRate;
    time_scale = cfg.timeScale;
    users = cfg.usersUrl;
    users_owner = cfg.usersOwner;
    users_names_key = cfg.usersNamesKey;
    admin_keys = cfg.adminKeys;
    removed_grace = cfg.removedGrace;
    users_every = cfg.usersEvery;
    control_key = cfg.controlKey;
    network_attach = cfg.networkAttach;
    network_attach_group = cfg.networkAttachGroup;
    compute_now = cfg.computeNow;
    compute_wake = cfg.computeWake;
    compute_game = cfg.computeGame;
    inherit (cfg) copies;
    relay_per_hour = cfg.relayPerHour;
  };
  file = pkgs.writeText "commonty-storage-box.json" (builtins.toJSON settings);
  bind = pkgs.writeShellApplication {
    name = "commonty-storage-bind";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.openssl
      pkgs.tpm2-tools
      cfg.package
    ];
    runtimeEnv = {
      BOX = cfg.name;
      KEY_FILE = cfg.keyFile;
      TPM_KEY = cfg.tpmKey;
      PCR_BANK = cfg.pcrBank;
      CONFIG = "${file}";
    };
    text = builtins.readFile ../../base/disks/unlock/lib.sh + builtins.readFile ./bind.sh;
  };
in
{
  imports = [
    ../../base/system/memory.nix
    ../../base/system/tpm.nix
  ];

  options.commonty.storage = {
    enable = lib.mkEnableOption "the piece server";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/storage/package.nix { };
    };
    ownersFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The file holding root storage keys of owners the box serves besides the users log's members, one per line (the box's storage-owner secret, read when the server starts). A box reading the users log needs none (docs/design/storage.md, Placement); one without it serves this list alone. The box itself has no owner: each owner's pieces and records live apart, checked against that owner's own account.";
    };
    region = lib.mkOption {
      type = lib.types.str;
      default = "unknown";
      description = "Offline and tests only. A box's region is where the storage Worker sees its address, and its home the boxes seen at that address: the Worker signs both, and placement uses only that (docs/design/storage.md, Placement).";
    };
    home = lib.mkOption {
      type = lib.types.str;
      default = "unknown";
      description = "Offline and tests only, as region.";
    };
    name = lib.mkOption {
      type = lib.types.str;
      default = config.networking.hostName;
    };
    address = lib.mkOption {
      type = lib.types.str;
      default = "0.0.0.0";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 7480;
    };
    # the house network only: the relay reaches the box from elsewhere
    openFirewall = lib.mkOption {
      type = lib.types.bool;
      default = true;
    };
    dataDir = lib.mkOption {
      type = lib.types.str;
      default = "/data/storage";
      description = "The piece store, on the encrypted data dataset.";
    };
    diskDirs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = map (p: "/disks/${p}/storage") (lib.attrByPath [ "commonty" "disks" "dataPools" ] [ ] config);
      description = "The piece stores of the box's other data disks, disk 1 first (disk 0 is dataDir): each a place of its own. A disk that fails or is gone keeps its number, served as down.";
    };
    diskStates = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = map (p: "/proc/spl/kstat/zfs/${p}/state") (lib.attrByPath [ "commonty" "disks" "dataPools" ] [ ] config);
      description = "Where each of diskDirs' disks says whether it is whole (its pool's state), in the same order.";
    };
    keyFile = lib.mkOption {
      type = lib.types.str;
      default = "/data/storage-key/box.key";
      description = "The box's storage key, made on first start; encrypted at rest with the dataset.";
    };
    peers = lib.mkOption {
      type = lib.types.listOf peer;
      default = [ ];
    };
    checkers = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "[0-9a-f]{64}");
      default = lib.optional (cfg.workerKey != null) cfg.workerKey;
      description = "Keys allowed to spot-check this box: the storage Worker's.";
    };
    relay = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = cfg.worker;
    };
    convertSocket = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The Movies converter service's socket (os/services/movies): with one, the box converts its owners' videos for their devices on the transport. null: it does not.";
    };
    # the transport (docs/design/transport.md): iroh on UDP 7481, before the
    # house address and the relay
    transport = lib.mkOption {
      type = lib.types.bool;
      default = true;
    };
    transportRelay = {
      url = lib.mkOption {
        type = lib.types.nullOr (lib.types.strMatching "https://[a-z0-9.-]+");
        default = null;
        description = "This box's own relay for the transport, as nodes reach it (relay-<box>.<domain>, through its tunnel). null: none.";
      };
      port = lib.mkOption {
        type = lib.types.port;
        default = 7482;
        description = "Where the relay listens, on this box only: its tunnel carries it.";
      };
    };
    # docs/design/transport.md, Members-only relay addresses
    publicRelay = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Offer a relay on the internet when the box can be reached there: its router is asked to map TCP 443 and UDP 7842, and it is a relay once a box of another home reaches it from outside. Its address goes only to members, boxes and guests, in its signed record; never public DNS.";
      };
      address = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = "The public IP the owner forwarded TCP 443 and UDP 7842 at, when the router maps nothing. null: what the router maps, or what other relays see.";
      };
      checkEvery = lib.mkOption {
        type = lib.types.ints.positive;
        default = 3600;
        description = "Seconds between reads of the signed boxes list, each with a check of other homes' relays from here.";
      };
    };
    via = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = fleet.transportRelays or [ ];
      description = "Relays on our boxes the transport goes through when no direct path works.";
    };
    worker = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = fleet.storageUrl or null;
      description = "The storage Worker: repair leases and reports.";
    };
    workerKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = fleet.storageWorkerKey or null;
      description = "The Worker's public key, which signs repair receipts.";
    };
    repairEvery = lib.mkOption {
      type = lib.types.ints.positive;
      default = 300;
    };
    repairRate = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 0;
      description = "Bytes a second repair may use; 0 for no limit.";
    };
    # the fleet's public files (the map) as the release names them
    # (docs/design/storage.md, Public fleet files: Delivery): the box with
    # the most room fetches what is new, paced, and puts its pieces on the others
    publicIndex = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default =
        let
          sources = fleet.releaseSources or [ ];
        in
        if sources == [ ] then null else "${lib.removeSuffix "/" (builtins.head sources)}/download/map/map.signed";
      description = "The signed index of the fleet's public files; null to fetch none.";
    };
    publicEvery = lib.mkOption {
      type = lib.types.ints.positive;
      default = 6 * 3600;
      description = "Seconds between looks at the index.";
    };
    publicRate = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 10000000;
      description = "Bytes a second a box fetching a public file may take; 0 for no limit.";
    };
    tpmKey = lib.mkOption {
      type = lib.types.str;
      default = "/boot/commonty/unlock/sig";
      description = "The TPM key files (.pub, .priv) the box signs with for unlock and alerts.";
    };
    pcrBank = lib.mkOption {
      type = lib.types.str;
      default = lib.attrByPath [ "commonty" "unlock" "pcrBank" ] "sha256" config;
    };
    # members an admin removed (docs/design/storage.md, Removing a member)
    usersUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default =
        if (fleet.usersOwner or null) == null then
          null
        else if (fleet.usersUrl or null) != null then
          fleet.usersUrl
        else
          "https://users.commonty.org";
      description = "The users service, whose names log the box reads and checks whole for members an admin removed: it serves them nothing from then on, and erases their pieces after removedGrace.";
    };
    usersOwner = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = fleet.usersOwner or null;
      description = "The fleet's key at the users service, which the log is checked against.";
    };
    usersNamesKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = fleet.usersNamesKey or null;
      description = "Pinned names attester for shared-content authorization and ordered heads.";
    };
    # the private networks (docs/design/compute.md, Networking): their
    # records over the feed, their router on this box's transport
    controlKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = fleet.controlKey or null;
      description = "The controller's key that signs placements. null: no private networks on this box.";
    };
    networkAttach = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = "/run/commonty-network/attach.sock";
      description = "The socket the compute service asks for a VM's link on (commonty_network::vm::request).";
    };
    computeNow = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The compute service's now.sock (os/services/compute): with it, the owners' devices hear what their computers on this box are doing. null: they do not.";
    };
    computeWake = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The compute service's wake.sock (os/services/compute): with it, a packet for an asleep game server on this box starts it. null: it does not.";
    };
    relayPerHour = lib.mkOption {
      type = lib.types.ints.positive;
      default = 300;
      description = "The most frames this box sends through the Cloudflare relay (the storage Worker) in an hour, whatever repair wants: past it the relay counts as away until the hour turns. Tests whose homes meet only through the relay raise it.";
    };
    copies = lib.mkOption {
      type = lib.types.nullOr lib.types.attrs;
      default =
        let
          git = config.commonty.git or { enable = false; };
          mail = config.commonty.mail or { enable = false; };
          mib = 1024 * 1024;
        in
        {
          # the fleet services this box can run, as their contracts ask
          # (os/services/control): the boxes place them across homes
          fleet =
            lib.optional git.enable {
              name = "git";
              want = 2;
              cpu_millis = 500;
              memory = 512 * mib;
              local = "${git.address}:${toString git.port}";
            }
            ++ lib.optional mail.enable {
              name = "mail";
              want = 2;
              cpu_millis = 200;
              memory = 256 * mib;
            };
          front = "127.0.0.1:7495";
          sites = lib.optional git.enable {
            hosts = [ "*" ];
            service = "git";
          };
        };
      defaultText = lib.literalMD "git and mail as this box runs them, the front door on 127.0.0.1:7495";
      description = "Copies across homes (docs/design/addresses.md): the fleet services this box can run, its room, its front door. null: none.";
    };
    computeGame = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The compute service's game.sock (os/services/compute): with it, the devices on a game server's network reach its runner, as their place there allows. null: they do not.";
    };
    networkAttachGroup = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The group that may use the attach socket: the compute service's. null: the storage service's own.";
    };
    adminKeys = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = fleet.adminKeys or [ ];
      description = "The admin keys that sign the log's first invite.";
    };
    usersEvery = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 300;
      description = "Seconds between reads of the users log: a ban or a new recovery key reaches the box at most this much later (docs/internal/cloudflare-budget.md).";
    };
    removedGrace = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 30 * 24 * 60 * 60;
      description = "Seconds a removed member's pieces stay, refused, before the box erases them.";
    };
    # tests only: silence counts this many times faster
    timeScale = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.worker == null || cfg.workerKey != null;
        message = "commonty.storage.worker needs workerKey, to trust its receipts";
      }
      {
        assertion = cfg.usersOwner != null || cfg.ownersFile != null;
        message = "commonty.storage serves the users log's members (usersOwner) or, with no users service, the owners in ownersFile";
      }
    ];
    users.users.commonty-storage = {
      isSystemUser = true;
      group = "commonty-storage";
    };
    users.groups.commonty-storage = { };
    systemd.tmpfiles.settings.commonty-storage = {
      ${cfg.dataDir}.d = {
        user = "commonty-storage";
        group = "commonty-storage";
        mode = "0700";
      };
      ${dirOf cfg.keyFile}.d = {
        user = "commonty-storage";
        group = "commonty-storage";
        mode = "0700";
      };
    };
    networking.firewall.allowedTCPPorts =
      lib.optional cfg.openFirewall cfg.port
      # the public relay's TLS (relay_check::RELAY_TCP)
      ++ lib.optional (cfg.publicRelay.enable && cfg.transport) 443;
    # the transport's UDP port, where peers punch through to (link::PORT),
    # and the public relay's address discovery (relay_check::RELAY_UDP)
    networking.firewall.allowedUDPPorts =
      lib.optional (cfg.openFirewall && cfg.transport) 7481
      ++ lib.optional (cfg.publicRelay.enable && cfg.transport) 7842;
    # restarted with backoff, and the last service shed for memory
    commonty.shed.commonty-storage = {
      keep = true;
      cover = "the other boxes serve its pieces (2+1) and repair rebuilds what it held";
    };
    environment.systemPackages = [ cfg.package ];
    environment.etc."commonty-storage/box.json".source = file;
    systemd.services.commonty-storage = {
      description = "The piece server";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "systemd-tmpfiles-setup.service"
      ];
      unitConfig.RequiresMountsFor = [
        cfg.dataDir
        (dirOf cfg.keyFile)
      ];
      environment.COMMONTY_STORAGE_BOX_CONFIG = "${file}";
      serviceConfig = {
        ExecStartPre = [
          # each data disk's store, set up only on the mounted disk: one not
          # here stays absent, and is served as down
          "+${pkgs.writeShellScript "commonty-storage-disks" (lib.concatMapStrings (d: ''
            if ${pkgs.util-linux}/bin/mountpoint -q ${dirOf d}; then
              ${pkgs.coreutils}/bin/install -d -o commonty-storage -g commonty-storage -m 0700 ${d}
            fi
          '') cfg.diskDirs)}"
          # the key is made by the server's own user, then vouched for by the TPM
          "${cfg.package}/bin/commonty-storage-box key"
          "+${config.commonty.tpm.run} ${lib.getExe bind}"
        ];
        ExecStart = "${cfg.package}/bin/commonty-storage-box serve";
        # a thread stuck on a failed disk does not hold up a shutdown for long
        TimeoutStopSec = "20s";
        # the piece server never takes the box down: past a quarter of its
        # memory it is stopped and started again, never swapped
        MemoryMax = "25%";
        MemorySwapMax = 0;
        User = "commonty-storage";
        Group = "commonty-storage";
        # the attach socket is handed to the compute service's group, which
        # only a member may give a file to
        SupplementaryGroups = lib.optional (cfg.networkAttachGroup != null) cfg.networkAttachGroup;
        # the live change feed's local socket: the box's other programs (mail,
        # git, CI), all of this group, tell it what they stored
        RuntimeDirectory = [
          "commonty-feed"
          "commonty-network"
        ];
        RuntimeDirectoryMode = "0750";
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadWritePaths = [
          cfg.dataDir
          (dirOf cfg.keyFile)
        ]
        ++ map (d: "-${d}") cfg.diskDirs;
        PrivateTmp = true;
        PrivateDevices = true;
        # the vouching step before the server (with full privileges, outside the
        # private /dev) still needs the unit's device policy to let it at the TPM
        DeviceAllow = [ "/dev/tpmrm0 rw" ];
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
          # the transport watches the network's interfaces and routes
          "AF_NETLINK"
        ];
        RestrictNamespaces = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        # the public relay listens on 443; nothing else
        AmbientCapabilities = lib.optional (cfg.publicRelay.enable && cfg.transport) "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = if cfg.publicRelay.enable && cfg.transport then "CAP_NET_BIND_SERVICE" else "";
      };
    };
  };
}
