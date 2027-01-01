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
    state_dir = cfg.stateDir;
    retention_socket = cfg.retentionSocket;
    retention_custodian_socket = cfg.retentionCustodianSocket;
    retention_reserve_bytes = cfg.retentionReserveBytes;
    retention_time_policy = cfg.retentionTimePolicy;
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
    relay_counted = cfg.relayCounted;
    retention_poll_every = cfg.retentionPollEvery;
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
    home_devices = if cfg.homeDevices then homeSocket else null;
    home_owner = if cfg.homeDevices || cfg.wayOut then "/run/commonty-control/owner.json" else null;
    way_out = if cfg.wayOut then wayOutSocket else null;
    ai = cfg.ai;
    inherit (cfg) copies;
  };
  file = pkgs.writeText "commonty-storage-box.json" (builtins.toJSON settings);
  homeSocket = "/run/commonty-home/sock";
  wayOutSocket = "/run/commonty-way-out/sock";
  snapshotAncestors = path:
    [ "-${if path == "/" then "" else path}/.zfs" ] ++ lib.optionals (path != "/") (snapshotAncestors (dirOf path));
  retentionMappings = lib.imap0 (disk: root: {
    inherit disk root;
    socket = cfg.retentionSocket;
    state = if disk == 0 then cfg.stateDir else "${cfg.stateDir}/disk-${toString disk}";
  }) ([ cfg.dataDir ] ++ cfg.diskDirs);
  migrateRetention = pkgs.writeShellScript "commonty-retention-migrate" ''
    set -eu
    needs_migration=0
    ${lib.concatMapStrings (d: ''
      if [ -d ${lib.escapeShellArg d} ] && [ ! -f ${lib.escapeShellArg "${d}/.retention-isolated-v1"} ]; then needs_migration=1; fi
      if [ -e ${lib.escapeShellArg d} ] && [ -n "$(${pkgs.findutils}/bin/find ${lib.escapeShellArg d} -xdev -type l -print -quit)" ]; then
        echo "retention migration refuses symlinks in ${d}" >&2; exit 1
      fi
    '') ([ cfg.dataDir ] ++ cfg.diskDirs)}
    # Stop every old writer before changing ownership. Killing the cgroups
    # also closes writable descriptors opened before the new permissions.
    # Their replacements are ordered after the retention service.
    if [ "$needs_migration" = 1 ]; then
      ${pkgs.systemd}/bin/systemctl kill --kill-whom=all --signal=KILL commonty-storage.service commonty-mail.service commonty-git.service 2>/dev/null || true
      for service in commonty-storage.service commonty-mail.service commonty-git.service; do
        group=$(${pkgs.systemd}/bin/systemctl show --property=ControlGroup --value "$service" 2>/dev/null || true)
        attempts=0
        while [ -n "$group" ] && [ -f "/sys/fs/cgroup$group/cgroup.events" ] && ${pkgs.gnugrep}/bin/grep -q '^populated 1$' "/sys/fs/cgroup$group/cgroup.events"; do
          attempts=$((attempts + 1))
          if [ "$attempts" -ge 80 ]; then
            echo "retention migration refused: old writer cgroup $service still populated" >&2
            exit 1
          fi
          ${pkgs.coreutils}/bin/sleep 0.25
        done
      done
    fi
    ${pkgs.coreutils}/bin/install -d -o commonty-storage -g commonty-storage -m 0700 ${lib.escapeShellArg cfg.stateDir}
    ${lib.concatMapStrings (d: ''
      if ${pkgs.util-linux}/bin/mountpoint -q ${lib.escapeShellArg (dirOf d)}; then
        ${pkgs.coreutils}/bin/install -d -o commonty-retention -g commonty-retention -m 0700 ${lib.escapeShellArg d}
      fi
    '') cfg.diskDirs}
    # Recheck after old cgroups have exited: an old writer could have changed
    # a path between the first scan and being stopped.
    ${lib.concatMapStrings (d: ''
      if [ -d ${lib.escapeShellArg d} ] && [ -n "$(${pkgs.findutils}/bin/find ${lib.escapeShellArg d} -xdev -type l -print -quit)" ]; then
        echo "retention migration refuses a changed symlink path" >&2; exit 1
      fi
    '') ([ cfg.dataDir ] ++ cfg.diskDirs)}
    ${cfg.package}/bin/commonty-retention --config ${file} prepare
    ${lib.concatMapStrings (d: ''
      if [ -d ${lib.escapeShellArg d} ]; then
        if [ -n "$(${pkgs.findutils}/bin/find ${lib.escapeShellArg d} -xdev -type l -print -quit)" ]; then
          echo "retention migration refuses symlinks in ${d}" >&2
          exit 1
        fi
        ${pkgs.coreutils}/bin/chown -R commonty-retention:commonty-retention ${lib.escapeShellArg d}
        ${pkgs.coreutils}/bin/chmod -R u+rwX,go-rwx ${lib.escapeShellArg d}
        ${pkgs.coreutils}/bin/touch ${lib.escapeShellArg "${d}/.retention-isolated-v1"}
        ${pkgs.coreutils}/bin/chown commonty-retention:commonty-retention ${lib.escapeShellArg "${d}/.retention-isolated-v1"}
      fi
    '') ([ cfg.dataDir ] ++ cfg.diskDirs)}
    ${pkgs.coreutils}/bin/chown -R commonty-storage:commonty-storage ${lib.escapeShellArg cfg.stateDir}
    ${pkgs.coreutils}/bin/chmod -R u+rwX,go-rwx ${lib.escapeShellArg cfg.stateDir}
  '';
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
    ../../base/disks/back.nix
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
    stateDir = lib.mkOption {
      type = lib.types.str;
      default = "/data/storage-state";
      description = "Ordinary service policy/cache state; committed payloads stay in the separately owned dataDir.";
    };
    retentionSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/commonty-retention/store.sock";
      description = "Local socket of the separate committed-storage authority.";
    };
    readers = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Accounts in the socket's group that may only read the store: programs strangers talk to.";
    };
    retentionCustodianSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/commonty-retention-custodian/sign.sock";
      description = "Root custodian signs durable receipts only after independent held snapshot coverage.";
    };
    retentionReserveBytes = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 64 * 1024 * 1024;
      description = "Per-disk capacity unavailable to ordinary uploads, reserved for retention metadata and recovery work.";
    };
    retentionTimePolicy = lib.mkOption {
      type = lib.types.nullOr lib.types.attrs;
      default = null;
      description = "Root-controlled independent signed-time authority policy. null selects pinned defaults; existing obligations retain their original policy.";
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
      description = "The users service, whose names log the box reads and checks for member authorization. Account removal does not bypass storage retention; physical erasure is blocked until verified retention authorization exists.";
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
    homeDevices = lib.mkOption {
      type = lib.types.bool;
      default = cfg.transport;
      defaultText = lib.literalExpression "config.commonty.storage.transport";
      description = "Let this box's owner look at the home it stands in from their devices and switch devices there on for their private network (docs/design/compute.md, Devices at home). Nothing there is looked at or reached until they do.";
    };
    wayOut = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Let this box's owner allow their own devices to use its internet connection (docs/design/network-way-out.md). Nothing is carried until they do.";
    };
    ai = lib.mkOption {
      type = lib.types.nullOr (lib.types.attrsOf lib.types.str);
      default = null;
      description = "The AI service's two sockets, the file that says whose the box is, and the mark that they turned AI on (os/services/ai): with it, the owner's devices are answered by the box's model. null: they are not.";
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
      description = "Legacy removal grace in seconds. Expiry does not authorize physical deletion: storage retention must independently permit reclamation, which is currently blocked.";
    };
    relayCounted = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Tests only. A relay over plain http, the tests' stand-in for Cloudflare's, counts against the box's relay budget as the real one does.";
    };
    # tests only: silence counts this many times faster
    timeScale = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
    };
    # tests only: seconds between the retention authority's cleanup rounds
    retentionPollEvery = lib.mkOption {
      type = lib.types.ints.positive;
      default = 60;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = lib.all (d: cfg.stateDir != d && !(lib.hasPrefix "${d}/" cfg.stateDir)) ([ cfg.dataDir ] ++ cfg.diskDirs);
        message = "commonty.storage.stateDir must be outside every protected data directory";
      }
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
    # a user of its own, which its firewall knows it by
    users.users.commonty-way-out = lib.mkIf cfg.wayOut {
      isSystemUser = true;
      group = "commonty-way-out";
    };
    users.groups.commonty-way-out = lib.mkIf cfg.wayOut { };
    # not its unit's name, which systemd gives the user it makes for it
    users.groups.commonty-home-devices = lib.mkIf cfg.homeDevices { };
    users.users.commonty-retention = {
      isSystemUser = true;
      group = "commonty-retention";
    };
    users.groups.commonty-retention = { };
    systemd.tmpfiles.settings.commonty-storage = {
      ${cfg.dataDir}.d = {
        user = "commonty-retention";
        group = "commonty-retention";
        mode = "0700";
      };
      ${cfg.stateDir}.d = {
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
    # iroh's default QUIC limits hold up to 65,536 handshakes before our
    # accept loop takes them, each with its first datagram uncounted
    # (docs/internal/audit-network-hardware.md). An MTU-sized first datagram
    # keeps that under the piece server's MemoryMax; these rules keep larger
    # (fragmented) datagrams and handshake floods from one source out.
    networking.nftables.enable = lib.mkIf cfg.transport true;
    networking.nftables.tables.commonty-transport = lib.mkIf cfg.transport {
      family = "inet";
      content = builtins.readFile ../../../core/transport/firewall.nft;
    };
    # restarted with backoff, and the last service shed for memory
    commonty.shed = lib.genAttrs [ "commonty-storage" "commonty-retention" "commonty-retention-custodian" ] (_: {
      keep = true;
      cover = "the other boxes serve committed pieces and repair rebuilds missing copies";
    });
    # All processes serving storage share the original quarter-of-RAM ceiling.
    # Child limits are additional isolation, not additive entitlements.
    # what members' computers never take from storage (os/services/compute/
    # capability.nix); a slice's protection needs its parent's
    systemd.slices.commonty.sliceConfig.MemoryMin = "2G";
    systemd.slices.commonty-storage.sliceConfig = {
      MemoryMin = "2G";
      MemoryMax = "25%";
      MemorySwapMax = 0;
      TasksMax = 256;
      CPUWeight = 50;
      IOWeight = 50;
    };
    environment.systemPackages = [ cfg.package ];
    environment.etc."commonty-storage/box.json".source = file;
    environment.etc."commonty-storage/retention.json".text = builtins.toJSON retentionMappings;
    # a data disk that came back is opened anew (os/base/disks/back.sh)
    commonty.disks.back.units = [
      "commonty-retention.service"
      "commonty-storage.service"
    ];

    systemd.services.commonty-retention = {
      description = "Isolated committed-storage and retention authority";
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-storage.service" "commonty-mail.service" "commonty-git.service" ];
      after = [ "systemd-tmpfiles-setup.service" "commonty-retention-custodian.service" ];
      requires = [ "commonty-retention-custodian.service" ];
      unitConfig.RequiresMountsFor = [ cfg.dataDir cfg.stateDir ];
      environment.COMMONTY_STORAGE_BOX_CONFIG = "${file}";
      environment.RAYON_NUM_THREADS = "2";
      # disposable accounting caches, rebuilt at start, on disk rather than in /tmp
      environment.COMMONTY_USAGE_CACHE = "/var/cache/commonty-retention";
      environment.COMMONTY_RETENTION_READERS = lib.mkIf (cfg.readers != [ ]) (lib.concatStringsSep " " cfg.readers);
      serviceConfig = {
        Slice = lib.mkForce "commonty-storage.slice";
        MemoryMax = "20%";
        MemorySwapMax = 0;
        TasksMax = 96;
        ExecStartPre = "+${migrateRetention}";
        ExecStart = "${cfg.package}/bin/commonty-retention serve";
        # a thread stuck on a failed disk holds up a shutdown for seconds, not
        # minutes: past this systemd gives up on it (tests/storage/disks.py)
        TimeoutStopSec = "10s";
        User = "commonty-retention";
        SupplementaryGroups = [ "commonty-retention" ];
        # Old snapshots can contain pre-migration receipt keys. Only the root
        # custodian may access snapshot views after the identity moves.
        InaccessiblePaths = lib.unique (lib.concatMap snapshotAncestors ([ cfg.dataDir ] ++ cfg.diskDirs));
        # The socket is reachable by the ordinary services, but committed
        # directories are 0700 and owned by the distinct retention UID.
        Group = "commonty-storage";
        RuntimeDirectory = "commonty-retention";
        RuntimeDirectoryMode = "0750";
        CacheDirectory = "commonty-retention";
        CacheDirectoryMode = "0700";
        UMask = "0077";
        Restart = "on-failure";
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadWritePaths = [ cfg.dataDir cfg.stateDir ] ++ map (d: "-${d}") cfg.diskDirs;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        # Signed-time authorities are contacted by the authority itself.
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        RestrictNamespaces = true;
        CapabilityBoundingSet = "";
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
      };
    };
    systemd.services.commonty-retention-custodian = {
      description = "Root-held storage snapshot coverage and receipt signer";
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-retention.service" ];
      after = [ "systemd-tmpfiles-setup.service" ];
      environment.COMMONTY_STORAGE_BOX_CONFIG = "${file}";
      environment.RAYON_NUM_THREADS = "2";
      environment.COMMONTY_USAGE_CACHE = "/var/cache/commonty-retention-custodian";
      path = [ config.boot.zfs.package ];
      serviceConfig = {
        Slice = lib.mkForce "commonty-storage.slice";
        MemoryMax = "20%";
        MemorySwapMax = 0;
        TasksMax = 96;
        ExecStart = "${cfg.package}/bin/commonty-retention custodian";
        TimeoutStopSec = "10s";
        User = "root";
        Group = "commonty-retention";
        RuntimeDirectory = "commonty-retention-custodian";
        RuntimeDirectoryMode = "0750";
        StateDirectory = "commonty-retention-custodian";
        StateDirectoryMode = "0700";
        CacheDirectory = "commonty-retention-custodian";
        CacheDirectoryMode = "0700";
        UMask = "0077";
        Restart = "on-failure";
        NoNewPrivileges = true;
        ProtectHome = true;
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
      };
    };
    systemd.services.commonty-retention-snapshots = {
      description = "Root-owned immutable storage snapshot holds";
      requires = [ "commonty-retention.service" ];
      after = [ "commonty-retention.service" ];
      path = [ pkgs.zfs ];
      environment.COMMONTY_STORAGE_BOX_CONFIG = "${file}";
      environment.RAYON_NUM_THREADS = "2";
      serviceConfig = {
        Slice = lib.mkForce "commonty-storage.slice";
        MemoryMax = "20%";
        MemorySwapMax = 0;
        TasksMax = 96;
        Type = "oneshot";
        User = "root";
        ExecStart = "${cfg.package}/bin/commonty-retention snapshots";
        TimeoutStopSec = "10s";
        StateDirectory = "commonty-retention-snapshots";
        StateDirectoryMode = "0700";
        UMask = "0077";
        ProtectHome = true;
        NoNewPrivileges = true;
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
      };
    };
    systemd.timers.commonty-retention-snapshots = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "2m";
        OnUnitActiveSec = "15m";
        Unit = "commonty-retention-snapshots.service";
      };
    };
    # the only program here that touches the home's network: it looks when the
    # owner asks, and connects to what they switched on. It has no key, no
    # list and none of the box's files, and reaches private addresses only,
    # so nothing it is told by a device there gets further
    systemd.services.commonty-home = lib.mkIf cfg.homeDevices {
      description = "Devices in this box's home, for its owner";
      wantedBy = [ "multi-user.target" ];
      after = [ "commonty-storage.service" ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/commonty-storage-box home ${homeSocket}";
        DynamicUser = true;
        # its own, never the storage service's: that group reaches the
        # storage authority, which asks nobody who they are. The storage
        # service is in it, and nobody else
        Group = "commonty-home-devices";
        RuntimeDirectory = "commonty-home";
        RuntimeDirectoryMode = "0750";
        StateDirectory = "commonty-home";
        StateDirectoryMode = "0700";
        Restart = "always";
        RestartSec = 5;
        MemoryMax = "128M";
        TasksMax = 32;
        IPAddressDeny = "any";
        IPAddressAllow = [
          "10.0.0.0/8"
          "172.16.0.0/12"
          "192.168.0.0/16"
        ];
        # should a file's own rights ever be wrong
        InaccessiblePaths = [
          "-${cfg.dataDir}"
          "-${cfg.stateDir}"
          "-${dirOf cfg.keyFile}"
          "-/run/commonty-feed"
          "-/run/commonty-network"
          "-/run/commonty-control"
        ]
        ++ map (d: "-${d}") cfg.diskDirs;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_UNIX"
        ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" ];
        CapabilityBoundingSet = "";
        AmbientCapabilities = "";
      };
    };
    # the program that opens the connections of the owner's devices to the
    # internet: no key, no list, none of the box's files, and only behind its
    # firewall, which must be loaded first and whole
    systemd.services.commonty-way-out-firewall = lib.mkIf cfg.wayOut {
      description = "The way out's firewall";
      wantedBy = [ "multi-user.target" ];
      after = [
        "nftables.service"
        "network-online.target"
      ];
      wants = [ "network-online.target" ];
      # taken away with nftables' own, it comes back with it
      partOf = [ "nftables.service" ];
      # which stops with it
      unitConfig.Upholds = [ "commonty-way-out.service" ];
      path = [
        pkgs.iproute2
        pkgs.nftables
        pkgs.coreutils
      ];
      serviceConfig = {
        Type = "notify";
        NotifyAccess = "all";
        Restart = "always";
        RestartSec = 5;
      };
      # one transaction: never without the home's networks. They follow the
      # box's routes and name servers within seconds
      script = ''
        set -o pipefail
        box=${cfg.package}/bin/commonty-storage-box
        {
          echo 'table inet commonty-way-out'
          echo 'delete table inet commonty-way-out'
          $box way-out-firewall "$(id -u commonty-way-out)"
          $box way-out-home
        } | nft -f -
        ${pkgs.systemd}/bin/systemd-notify --ready
        ip monitor route | while true; do
          # each change of the routes, and each minute for the name servers
          read -t 60 -r _ || [ $? -gt 128 ] || exit 1
          $box way-out-home | nft -f -
        done
      '';
    };
    systemd.services.commonty-way-out = lib.mkIf cfg.wayOut {
      description = "The internet of this box's home, for its owner's devices";
      wantedBy = [ "multi-user.target" ];
      after = [
        "commonty-storage.service"
        "commonty-way-out-firewall.service"
      ];
      bindsTo = [ "commonty-way-out-firewall.service" ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/commonty-storage-box way-out ${wayOutSocket}";
        User = "commonty-way-out";
        # its own, never the storage service's, as commonty-home's
        Group = "commonty-way-out";
        RuntimeDirectory = "commonty-way-out";
        RuntimeDirectoryMode = "0750";
        Restart = "always";
        RestartSec = 5;
        # what four devices' connections hold when nobody reads any
        # (tests/network/way-out-full.py)
        MemoryMax = "768M";
        TasksMax = 32;
        LimitNOFILE = 8192;
        # after the box's own work
        CPUWeight = 20;
        # should a file's own rights ever be wrong
        InaccessiblePaths = [
          "-${cfg.dataDir}"
          "-${cfg.stateDir}"
          "-${dirOf cfg.keyFile}"
          "-/run/commonty-feed"
          "-/run/commonty-network"
          "-/run/commonty-control"
          "-/run/commonty-home"
        ]
        ++ map (d: "-${d}") cfg.diskDirs;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
        ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" ];
        CapabilityBoundingSet = "";
        AmbientCapabilities = "";
      };
    };
    systemd.services.commonty-storage = {
      description = "The piece server";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      requires = [ "commonty-retention.service" ];
      after = [
        "network-online.target"
        "systemd-tmpfiles-setup.service"
        "commonty-retention.service"
      ];
      unitConfig.RequiresMountsFor = [
        cfg.dataDir
        (dirOf cfg.keyFile)
      ];
      environment.COMMONTY_STORAGE_BOX_CONFIG = "${file}";
      environment.RAYON_NUM_THREADS = "2";
      serviceConfig = {
        Slice = lib.mkForce "commonty-storage.slice";
        ExecStartPre = [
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
        SupplementaryGroups =
          lib.optional (cfg.networkAttachGroup != null) cfg.networkAttachGroup
          # the sockets of the two programs that take data from outside
          ++ lib.optional cfg.homeDevices "commonty-home-devices"
          ++ lib.optional cfg.wayOut "commonty-way-out";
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
          cfg.stateDir
          (dirOf cfg.keyFile)
        ];
        InaccessiblePaths = [ cfg.dataDir ] ++ map (d: "-${d}") cfg.diskDirs;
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
