# Four boxes in two homes, a laptop in the first and the storage Worker
# "outside" (served by node, reachable from both homes, as Cloudflare would be).
# Boxes in one home talk directly; between homes, through the relay.
{
  inputs,
  self,
  # only these boxes (all four when null), and each one's data disks besides
  # its first (tests/storage/disks.nix)
  only ? null,
  disks ? { },
  # boxes moved to a third home, behind its own address (tests/storage/protected.nix)
  thirdHome ? [ ],
  # retention's signed time from three test authorities on each box, which the
  # test moves on by the seconds in /run/roughtime-offset (tests/storage/expiry.nix)
  signedTime ? false,
  # boxes that start on the release before (flake.nix, released), its modules and its programs
  # (tests/storage/mixed.nix); each becomes this release in place by
  # /etc/next/bin/switch-to-configuration
  older ? [ ],
  # all boxes in the first home, finding each other only by what the storage
  # Worker and the boxes say, on a network as a house's is: they reach each
  # other directly. The Worker's caps on the relay are the real ones, and this
  # release's boxes count its relay as they count Cloudflare's (relayCounted)
  flat ? false,
  # seconds between reads of the signed boxes list, an hour as on a box when
  # null (transport.md); 60 is the least either release takes
  listEvery ? null,
}:
{ pkgs, lib, ... }:
let
  fixture = lib.importJSON ../../workers/storage/fixture.json;
  extra = name: disks.${name} or 0;
  # test keys, made by core/storage/net/examples/fixture.rs and checked in
  # core/storage/net/src/config.rs (places_are_what_the_worker_computes)
  boxes = lib.mapAttrs (
    n: b:
    if flat then
      b
      // {
        home = 1;
        ip = "10.1.0.1${lib.last (lib.stringToCharacters b.seed)}";
      }
    else if lib.elem n thirdHome then
      b
      // {
        home = 3;
        ip = "10.3.0.${lib.last (lib.splitString "." b.ip)}";
      }
    else
      b
  ) (lib.filterAttrs (n: _: only == null || lib.elem n only) allBoxes);
  allBoxes = {
    a1 = {
      seed = "11";
      hostId = "5a7e0011";
      key = "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737";
      place = "9275540960465460904";
      home = 1;
      ip = "10.1.0.11";
    };
    a2 = {
      seed = "12";
      hostId = "5a7e0012";
      key = "204040e364c10f2bec9c1fe500a1cd4c247c89d650a01ed7e82caba867877c21";
      place = "6840503509970869016";
      home = 1;
      ip = "10.1.0.12";
    };
    b1 = {
      seed = "13";
      hostId = "5a7e0013";
      key = "66cd608b928b88e50e0efeaa33faf1c43cefe07294b0b87e9fe0aba6a3cf7633";
      place = "16677092947899575199";
      home = 2;
      ip = "10.2.0.11";
    };
    b2 = {
      seed = "14";
      hostId = "5a7e0014";
      key = "20828bf5c5bdcacb684863336c202fb5599da48be5596615742170705beca9f7";
      place = "16222187508648577208";
      home = 2;
      ip = "10.2.0.12";
    };
  };
  cloudIp = home: "10.${toString home}.0.100";
  worker = home: "http://${cloudIp home}:8787";
  # the users Worker's logic with a made-up fleet (core/accounts/client/src/bin/
  # commonty-users-local.rs): its test admin key, names key and fleet key
  accounts = self.packages.${pkgs.stdenv.hostPlatform.system}.accounts;
  users = home: "http://${cloudIp home}:8788";
  usersAdmin = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBl/ayPhbIUyxqvIOPrNXqeJvgx2spIDNAOb+os9No1h";
  namesSeed = lib.concatStrings (lib.replicate 32 "07");
  namesKey = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
  usersOwner = lib.concatStrings (lib.replicate 32 "05");
  # the two members: the fleet's owner (an admin) and the other owner
  members = "ann=${fixture.owner_seed} bob=${fixture.account.other_root_seed}";
  # what each box says of where it is, everywhere it could: the same made-up
  # place for all, so pieces spread only by what the Worker signs
  region = _: "claimed";
  homeName = _: "claimed";
  # what Cloudflare would say of each home's connection (serve.mjs FAKE_CF):
  # home 1 in New York behind one address, home 2 in Germany behind another
  seenAs = {
    "1" = {
      cf = {
        continent = "NA";
        country = "US";
        regionCode = "NY";
        city = "New York";
      };
      address = "198.51.100.1";
    };
    "2" = {
      cf = {
        continent = "EU";
        country = "DE";
        regionCode = "BE";
        city = "Berlin";
      };
      address = "203.0.113.2";
    };
    "3" = {
      cf = {
        continent = "AS";
        country = "JP";
        regionCode = "13";
        city = "Tokyo";
      };
      address = "192.0.2.3";
    };
  };
  # one Worker's code behind this tree's stand-in for Cloudflare
  serviceOf = workers: pkgs.runCommand "storage-service" { } ''
    mkdir -p $out/storage $out/unlock
    cp ${workers + "/storage/worker.js"} $out/storage/worker.js
    cp ${../../workers/storage/local.mjs} $out/storage/local.mjs
    cp ${../../workers/storage/serve.mjs} $out/storage/serve.mjs
    cp ${../../workers/storage/socket.mjs} $out/storage/socket.mjs
    cp ${workers + "/unlock/worker.js"} $out/unlock/worker.js
  '';
  service = serviceOf ../../workers;
  released = inputs.released;
  releasedPackage = import ./released-package.nix { inherit pkgs; };
  # what enrolment makes on a real box (os/base/disks/unlock/enrol.sh): the TPM's
  # signing key under this boot's Secure Boot state, and its public half
  tpmKey = pkgs.writeShellApplication {
    name = "test-tpm-key";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.openssl
      pkgs.tpm2-tools
    ];
    runtimeEnv.PCR_BANK = "sha256";
    text = builtins.readFile ../../os/base/disks/unlock/lib.sh + ''
      dir=/boot/commonty/unlock
      mkdir -p "$dir" /var/lib/commonty
      primary
      signed_boot_policy
      tpm2_create -Q -C "$work/primary.ctx" -G ecc256:ecdsa-sha256 -L "$work/policy" \
        -a 'fixedtpm|fixedparent|sensitivedataorigin|sign|noda' -u "$dir/sig.pub" -r "$dir/sig.priv"
      flush
      primary
      tpm2_load -Q -C "$work/primary.ctx" -u "$dir/sig.pub" -r "$dir/sig.priv" -c "$work/sign.ctx"
      tpm2_readpublic -Q -c "$work/sign.ctx" -f der -o "$work/spki"
      flush
      (umask 022 && base64 -w0 <"$work/spki" >/var/lib/commonty/box-key.spki)
    '';
  };
  # the data pool as a box has it: an encrypted dataset mounted at /data; and
  # each other data disk a pool of its own at /disks/data<i> (os/base/disks)
  pool =
    n:
    pkgs.writeShellScript "test-pool" (
      ''
        set -eu
        zpool create -f -o ashift=12 -O mountpoint=none data /dev/vdb
        head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > /run/data.key
        zfs create -o encryption=on -o keyformat=hex -o keylocation=file:///run/data.key \
          -o mountpoint=none data/enc
        zfs create -o mountpoint=/data data/enc/data
        systemd-tmpfiles --create --prefix=/data
      ''
      + lib.concatMapStrings (
        i:
        let
          p = "data${toString i}";
          dev = "/dev/disk/by-id/virtio-${p}";
        in
        ''
          zpool create -f -o ashift=12 -o failmode=continue -O atime=off -O mountpoint=none ${p} ${dev}
          head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > /run/${p}.key
          zfs create -o encryption=on -o keyformat=hex -o keylocation=file:///run/${p}.key \
            -o mountpoint=none ${p}/enc
          zfs create -o mountpoint=/disks/${p} ${p}/enc/data
        ''
      ) (lib.range 0 (n - 1))
    );
  package = self.packages.${pkgs.stdenv.hostPlatform.system}.storage;
  # the authorities' public keys, of seeds 1, 2 and 3 (tests/storage/roughtime.py)
  timeKeys = [
    [ 138 136 227 221 116 9 241 149 253 82 219 45 60 186 93 114 202 103 9 191 29 148 18 27 243 116 136 1 180 15 111 92 ]
    [ 129 57 119 14 168 125 23 95 86 163 84 102 195 76 126 204 203 141 138 145 180 238 55 162 93 246 15 91 143 201 179 148 ]
    [ 237 73 40 198 40 209 194 198 234 233 3 56 144 89 149 97 41 89 39 58 92 99 249 54 54 193 70 20 172 135 55 209 ]
  ];
  timePolicy = {
    authorities = lib.imap1 (i: k: {
      protocol = "Rfc10049";
      operator = "test-${toString i}";
      public_key = k;
      address = "127.0.0.1:${toString (5330 + i)}";
    }) timeKeys;
    quorum = 3;
    max_faulty = 1;
    max_radius_seconds = 10;
  };
  roughtime = pkgs.python3.withPackages (p: [ p.cryptography ]);
  address = ip: vlan: {
    virtualisation.vlans = [ vlan ];
    networking.interfaces."eth1".ipv4.addresses = lib.mkForce [
      {
        address = ip;
        prefixLength = 24;
      }
    ];
    networking.firewall.enable = true;
  };
  box = boxOf { };
  boxOf =
    {
      old ? false,
    }:
    name: b:
    { pkgs, config, nodes, ... }:
    {
      imports = [
        (if old then "${released}/os/services/storage" else ../../os/services/storage)
        (if old then "${released}/os/base/disks/release.nix" else ../../os/base/disks/release.nix)
        (address b.ip b.home)
        {
          # flat, a network as a house's is: a box names its address on the way
          # out (service.rs, lan_addrs), here the network the boxes share. Else
          # it names the emulator's own card, 10.0.2.15 on every machine: each
          # that dials it reaches itself, and everything goes by the relay. Nor
          # an IPv6 address of the documentation range, which the test network
          # gives and no house has: 0.46 refuses a box's whole list for one
          config.networking.interfaces.eth1.ipv6.addresses = lib.mkIf flat (lib.mkForce [ ]);
          config.networking.interfaces.eth1.ipv4.routes = lib.mkIf flat [
            {
              address = "192.0.2.0";
              prefixLength = 24;
              options.scope = "link";
            }
          ];
        }
        {
          # one name for the box in both its releases
          config.networking.hostName = lib.mkIf (older != [ ]) (lib.mkOverride 40 name);
          # the test framework leaves switch-to-configuration out of a machine
          config.system.switch.enable = lib.mkIf (older != [ ]) true;
        }
        (lib.optionalAttrs old {
          environment.etc.next.source = nodes."${name}next".system.build.toplevel;
        })
        {
          # the authorities start once the pools are there, as a box imports its
          # pools at boot before any service
          systemd.services.commonty-retention-custodian.after = [ "test-pool.service" ];
          systemd.services.commonty-retention-custodian.wants = [ "test-pool.service" ];
          systemd.services.commonty-retention.after = [ "test-pool.service" ];
          systemd.services.commonty-retention.wants = [ "test-pool.service" ];
        }
        {
          config = lib.optionalAttrs signedTime {
          systemd.services = lib.listToAttrs (
            map (
              i:
              lib.nameValuePair "roughtime-${toString i}" {
                wantedBy = [ "multi-user.target" ];
                before = [ "commonty-retention.service" ];
                serviceConfig.ExecStart = "${roughtime}/bin/python3 -I ${./roughtime.py} ${toString i} ${toString (5330 + i)} /run/roughtime-offset";
              }
            ) [ 1 2 3 ]
          );
          commonty.storage.retentionTimePolicy = timePolicy;
          # a round every two seconds, not every minute
          commonty.storage.retentionPollEvery = 2;
          };
        }
      ];
      # a failed data disk never holds up a shutdown, as on a box
      commonty.disks.release = map (i: "data${toString i}") (lib.range 0 (extra name - 1));
      virtualisation.memorySize = 2048;
      virtualisation.tpm.enable = true;
      # the other data disks after the first, each with its pool's name as
      # serial, so the test knows which to pull (empty<i+1>.qcow2)
      virtualisation.emptyDiskImages = [ 1024 ] ++ map (i: {
        size = 512;
        driveConfig.deviceExtraOpts.serial = "data${toString i}";
      }) (lib.range 0 (extra name - 1));
      boot.supportedFilesystems = [ "zfs" ];
      boot.kernelParams = [ "zfs.zfs_arc_max=67108864" ];
      networking.hostId = b.hostId;
      environment.systemPackages = [
        pkgs.python3
        pkgs.tpm2-tools
        pkgs.gdb
        pkgs.procps
      ];
      environment.etc."disk-writes.py".source = ./disk-writes.py;
      environment.variables.TPM2TOOLS_TCTI = "device:/dev/tpmrm0";
      systemd.services.test-pool = {
        wantedBy = [ "multi-user.target" ];
        path = [
          pkgs.coreutils
          config.boot.zfs.package
          config.systemd.package
        ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = pool (extra name);
        };
      };
      systemd.services.test-tpm-key = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = lib.getExe tpmKey;
        };
      };
      commonty.storage = {
        enable = true;
        package = if old then releasedPackage else package;
        publicRelay.checkEvery = lib.mkIf (listEvery != null) listEvery;
        region = region b.home;
        home = homeName b.home;
        inherit name;
        worker = worker b.home;
        workerKey = fixture.receipt.key;
        keyFile = "/var/lib/storage-key/box.key";
        diskDirs = map (i: "/disks/data${toString i}/storage") (lib.range 0 (extra name - 1));
        diskStates = map (i: "/proc/spl/kstat/zfs/data${toString i}/state") (lib.range 0 (extra name - 1));
        repairEvery = 5;
        # a quarter hour of silence is 15 seconds here
        timeScale = 60;
        # members an admin removed: read from the users log, erased after a minute here
        usersUrl = users b.home;
        inherit usersOwner;
        adminKeys = [ usersAdmin ];
        removedGrace = 60;
        # every read reaches the log: the test removes members and expects it at once
        usersEvery = 0;
        peers = lib.optionals (!flat) (lib.mapAttrsToList (n: p: {
          inherit (p) key;
          name = n;
          region = region p.home;
          home = homeName p.home;
          addrs = lib.optional (p.home == b.home) "http://${p.ip}:7480";
        }) (lib.filterAttrs (n: _: n != name) boxes));
      }
      // lib.optionalAttrs flat { relayCounted = true; };
      # restarted sooner than on a box, as the test kills it
      commonty.shed.commonty-storage = {
        restartSec = "1s";
        maxDelay = "4s";
      };
      # started by the test, once the Worker knows the boxes' TPM keys
      systemd.services.commonty-storage = {
        wantedBy = lib.mkForce [ ];
        after = [
          "test-pool.service"
          "test-tpm-key.service"
        ];
        # the test's own key, put in place before the server starts
        serviceConfig.ExecStartPre = lib.mkBefore [
          "+${pkgs.writeShellScript "box-key" ''
            ${pkgs.coreutils}/bin/install -d -o commonty-storage -m 700 /var/lib/storage-key
            printf '${lib.concatStrings (lib.replicate 32 "\\x${b.seed}")}' > /var/lib/storage-key/box.key
            ${pkgs.coreutils}/bin/chown commonty-storage /var/lib/storage-key/box.key
            ${pkgs.coreutils}/bin/chmod 600 /var/lib/storage-key/box.key
          ''}"
        ];
      };
    };
in
{
  nodes = lib.mapAttrs (n: boxOf { old = lib.elem n older; } n) boxes
  // lib.listToAttrs (map (n: lib.nameValuePair "${n}next" (box n boxes.${n})) older)
  // {
    cloud = {
      virtualisation.memorySize = 2048;
      virtualisation.vlans = [
        1
        2
      ]
      ++ lib.optional (thirdHome != [ ]) 3;
      networking.interfaces."eth1".ipv4.addresses = lib.mkForce [
        {
          address = cloudIp 1;
          prefixLength = 24;
        }
      ];
      networking.interfaces."eth2".ipv4.addresses = lib.mkForce [
        {
          address = cloudIp 2;
          prefixLength = 24;
        }
      ];
      networking.interfaces."eth3" = lib.mkIf (thirdHome != [ ]) {
        ipv4.addresses = lib.mkForce [
          {
            address = cloudIp 3;
            prefixLength = 24;
          }
        ];
      };
      networking.firewall.allowedTCPPorts = [
        8787
        8788
      ];
      environment.systemPackages = [ accounts ];
      environment.etc."users-local.seeds" = {
        mode = "0600";
        text = lib.concatStringsSep "\n" ([ namesSeed ] ++ lib.splitString " " members) + "\n";
      };
      systemd.services.users-local = {
        wantedBy = [ "multi-user.target" ];
        # the seeds on stdin, from a file only root reads, never on the command line
        serviceConfig.ExecStart = "${accounts}/bin/commonty-users-local serve 0.0.0.0:8788 -";
        serviceConfig.StandardInput = "file:/etc/users-local.seeds";
      };
      # started by the test with the boxes' TPM keys in /run/storage-worker.env
      systemd.services.storage-worker = {
        serviceConfig.EnvironmentFile = "/run/storage-worker.env";
        environment = {
          OWNER = fixture.owner;
          WORKER_SEED = fixture.receipt.seed;
          WORKER_KEY = fixture.receipt.key;
          FROM = "storage@example.org";
          TO = "me@example.org";
          MAILBOX = "/tmp/mailbox";
          CHECK_EVERY = "100000";
          PORT = "8787";
          # the removed members' table, from the users service beside it
          USERS_URL = "http://127.0.0.1:8788";
          NAMES_KEY = namesKey;
          REMOVED_EVERY = "2";
          REMOVED_GRACE = "60";
          # this relay bills nobody, and the test sends whole files and
          # repairs every five seconds through it (the caps: worker.js RELAY_BOX)
          RELAY_SCALE = if flat then "1" else "1000";
          FAKE_CF = builtins.toJSON (
            lib.mapAttrs' (_: b: lib.nameValuePair b.ip seenAs.${toString b.home}) boxes
          );
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${service}/storage/serve.mjs";
      }
      // lib.optionalAttrs (older != [ ]) {
        # which Worker runs is the test's to say, with the rows of the last
        script = ''exec ${pkgs.nodejs}/bin/node "$(cat /run/storage-worker.version)"/storage/serve.mjs'';
        serviceConfig = {
          EnvironmentFile = "/run/storage-worker.env";
          Environment = "ROWS=/var/lib/storage-worker.rows";
        };
      };
    };
    laptop = {
      imports = [ (address "10.1.0.20" 1) ];
      virtualisation.memorySize = 2048;
      environment.systemPackages = [
        package
        pkgs.curl
      ];
      # the device's program of the release before
      environment.etc.older = lib.mkIf (older != [ ]) { source = releasedPackage; };
    };
  };
  passthru.scriptEnv = {
    inherit (fixture) recovery owner owner_seed;
    inherit (fixture.account) other_owner other_recovery other_root_seed;
    boxes = lib.mapAttrs (n: b: {
      inherit (b) key home ip place;
      region = region b.home;
      homeName = homeName b.home;
    }) boxes;
    relay = worker 1;
    workerKey = fixture.receipt.key;
  }
  // lib.optionalAttrs (older != [ ]) {
    inherit older;
    workers = {
      old = "${serviceOf "${released}/workers"}";
      new = "${service}";
    };
  };
}
