{ inputs }:
{
  # one box: the fleet's settings, and the box's own facts as the installer
  # wrote them (fleet/boxes/<name>.json)
  mkBox =
    {
      name,
      fleet,
      facts,
      secrets ? null,
      modules ? [ ],
    }:
    let
      lib = inputs.nixpkgs.lib;
      # the top-level names, which sops leaves readable
      secretNames =
        if secrets == null then
          [ ]
        else
          builtins.concatMap (
            line:
            let
              m = builtins.match "([a-z0-9-]+):.*" line;
            in
            if m == null || builtins.head m == "sops" then [ ] else m
          ) (lib.splitString "\n" (builtins.readFile secrets));
      # a box keeps members' files once its facts have "storage" (where it
      # is the storage Worker says: region and home there are offline and test
      # fallbacks only), the fleet has the service, and it knows whom to
      # serve: the users log's members (usersOwner), and the owners its own
      # secrets list besides (commonty storage deploy, before the service)
      ownersSecret = lib.elem "storage-owner" secretNames;
      readsUsers = (fleet.usersOwner or null) != null;
      # and has the memory to store (capability.nix: 2 GiB at least)
      storageCapability = import ../services/storage/capability.nix { inherit lib; };
      stores = facts ? storage && fleet ? storageUrl && (readsUsers || ownersSecret)
        && storageCapability.stores { memoryGiB = (facts.memory or 0) / (1024 * 1024 * 1024); };
      # and takes members' mail into it once the fleet has the mail service
      # (docs/design/email.md): whose, from the users log, or its secrets
      mailAccounts = lib.elem "mail-accounts" secretNames;
      mails = stores && fleet ? mailUrl && (readsUsers || mailAccounts);
      # and serves public git repositories once the fleet names the site
      # (docs/design/git.md)
      gits = stores && fleet ? gitUrl && fleet ? usersUrl;
      # and reports to the control Worker, which places what it runs, once
      # the fleet names one and the box runs a service it places
      controls = stores && fleet ? controlUrl && fleet ? controlKey && readsUsers;
      compute = import ../services/compute/capability.nix { inherit lib; };
      ramGiB = (facts.memory or 0) / (1024 * 1024 * 1024);
      hosts = compute.hosts { inherit (facts) system; memoryGiB = ramGiB; };
    in
    lib.nixosSystem {
      specialArgs = { inherit inputs; };
      modules = [
        inputs.disko.nixosModules.disko
        inputs.lanzaboote.nixosModules.lanzaboote
        ./options.nix
        ./system/base.nix
        ./system/kernel.nix
        ./system/memory.nix
        ./system/watchdog.nix
        ./system/tpm.nix
        ./access/access.nix
        ./disks
        ./system/boot.nix
        ./disks/unlock
        ./access/secrets.nix
        ./access/tunnel.nix
        ./updates
        ./alerts
        ../services/storage
        ../services/movies
        ../services/ai
        ../services/mail
        ../services/git
        ../services/buckets
        ../services/links
        ../services/control
        ../services/ci
        ../services/compute
        (
          { config, ... }:
          {
            networking.hostName = name;
            networking.hostId = facts.hostId;
            nixpkgs.hostPlatform = facts.system;
            commonty = {
              inherit fleet;
              inherit (facts) disks initrdModules;
            };
            commonty.secretsFile = secrets;
            commonty.secretNames = secretNames;
            commonty.unlock.pcrBank = facts.pcrBank or "sha256";
            commonty.update.timeZone = facts.timeZone or "UTC";
            commonty.storage = lib.mkIf stores (
              {
                enable = true;
              }
              // lib.optionalAttrs ownersSecret {
                ownersFile = config.sops.secrets.storage-owner.path;
              }
              // (facts.storage or { })
            );
            commonty.git.enable = gits;
            # serving public buckets, once its facts name sites (docs/design/buckets.md)
            commonty.buckets = lib.mkIf (facts ? buckets) ({ enable = true; } // (facts.buckets or { }));
            # answering whoever opens a link, once its facts name the boxes to read from (docs/design/links.md)
            commonty.links = lib.mkIf (facts ? links) ({ enable = true; } // (facts.links or { }));
            # converting its owners' videos (docs/design/movies.md, Playing)
            commonty.movies.enable = stores && (facts.movies or true);
            # its owner may turn AI on in the app (docs/design/ai.md, A box of
            # your own), on a box the controller knows the owner of; off until then
            commonty.ai.enable = controls && ramGiB >= 12 && (facts.ai or true);
            commonty.control = lib.mkIf controls {
              enable = true;
              # the host id is the box's own and unique in the fleet already
              boxId = lib.fromHexString facts.hostId;
              boxEpoch = facts.controlEpoch or 1;
              capacity = {
                cpu_millis = 1000 * facts.cpus;
                memory_bytes = facts.memory;
                scratch_bytes = 0;
                named = [ ];
              };
              # the whole machine, signed with the release: what it counts
              # for in its owner's allowance (docs/design/compute.md)
              capabilities = [
                "box-cpu:${toString (1000 * facts.cpus)}"
                "box-memory:${toString (facts.memory / (1024 * 1024))}"
              ];
            };
            # runs CI jobs once its facts say how much it gives them, and it
            # reports to the controller (private jobs come through it):
            # docs/design/ci.md, Runner images and Carrying a private job
            commonty.ci = lib.mkIf (controls && facts ? ci) (
              let
                gib = 1024 * 1024 * 1024;
                pin = lib.importJSON ../../core/ci/images/pin.json;
                # the pin's guests speak the protocol this release's executor does
                protocol = lib.toInt (builtins.head (builtins.match ".*pub const GUEST_PROTOCOL: u32 = ([0-9]+);.*"
                  (builtins.readFile ../../core/ci/executor/src/lib.rs)));
                # the box's own key replaces these once its agent wrote it
                unset = lib.fixedWidthString 64 "0" "";
                ram = (facts.memory or 0) / gib;
                ci = import ../services/ci/capability.nix { inherit lib; };
                lean = ci.windowsLean { inherit (facts) system; memoryGiB = ram; };
              in
              {
                enable = lib.throwIfNot (pin.guest_protocol == protocol)
                  "core/ci/images/pin.json speaks guest protocol ${toString pin.guest_protocol}, the executor ${toString protocol}: move the pin"
                  true;
                settings = {
                  target_key = unset;
                  start_pins = {
                    fleet = fleet.usersOwner;
                    controller = fleet.controlKey;
                    controller_epoch = fleet.controlEpoch;
                    target = unset;
                  };
                };
                installed = {
                  images = { };
                  host_os = "Linux";
                  host_architecture = "X86_64";
                  apple_hardware = false;
                  maximum_cpu_millis = 1000 * facts.ci.cpus;
                  maximum_memory_bytes = facts.ci.memoryGiB * gib;
                  # the most one job may write; whether the pool can give
                  # it now, keeping a quarter free, the executor measures
                  # at each job's start (core/ci/executor/src/host.rs, admit)
                  maximum_scratch_bytes = ci.jobScratchGiB * gib;
                };
                images = {
                  # the lean Windows image on every box that can run Windows
                  # VMs (capability.nix), never by hand
                  build = lib.unique (facts.ci.images ++ lib.optional lean "windows-lean");
                  # the images' own revision, not the release's: an OS
                  # release that leaves them alone rebuilds none
                  inherit (pin) revision;
                  guestProtocol = pin.guest_protocol;
                  cpus = facts.ci.buildCpus or 1;
                  memoryGiB = ci.buildMemoryGiB { memoryGiB = ram; windowsLean = lean; };
                };
              }
            );
            # hosts members' remote computers once it reports to the
            # controller and its facts qualify (capability.nix), never by
            # hand; it builds their OS images itself (docs/design/compute.md)
            commonty.compute = lib.mkIf (controls && hosts) (
              let
                c = compute.capacity { inherit (facts) cpus; memoryGiB = ramGiB; };
              in
              {
                enable = true;
                capacity = {
                  inherit (c) cpuMillis;
                  memory = c.memoryMiB * 1024 * 1024;
                };
                imageBuild = {
                  revision = (lib.importJSON ../../core/compute/images/pin.json).revision;
                  memoryGiB = compute.imageBuildMemoryGiB;
                };
              }
            );
            commonty.mail = lib.mkIf mails {
              enable = true;
              accountsFile = lib.mkIf mailAccounts config.sops.secrets.mail-accounts.path;
            };
            sops.secrets = lib.mkMerge [
              (lib.mkIf (stores && ownersSecret) {
                storage-owner = {
                  owner = "commonty-storage";
                  restartUnits = [ "commonty-storage.service" ];
                };
              })
              (lib.mkIf (mails && mailAccounts) {
                mail-accounts = {
                  owner = "commonty-storage";
                  restartUnits = [ "commonty-mail.service" ];
                };
              })
            ];
          }
        )
      ]
      ++ modules;
    };
}
