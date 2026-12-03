# Four boxes in two homes, a laptop in the first and the storage Worker
# "outside" (served by node, reachable from both homes, as Cloudflare would be).
# Boxes in one home talk directly; between homes, through the relay.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  fixture = lib.importJSON ../../workers/storage/fixture.json;
  # test keys, made by storage/net/examples/fixture.rs and checked in
  # storage/net/src/config.rs (places_are_what_the_worker_computes)
  boxes = {
    a1 = {
      seed = "11";
      key = "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737";
      place = "9275540960465460904";
      home = 1;
      ip = "10.1.0.11";
    };
    a2 = {
      seed = "12";
      key = "204040e364c10f2bec9c1fe500a1cd4c247c89d650a01ed7e82caba867877c21";
      place = "6840503509970869016";
      home = 1;
      ip = "10.1.0.12";
    };
    b1 = {
      seed = "13";
      key = "66cd608b928b88e50e0efeaa33faf1c43cefe07294b0b87e9fe0aba6a3cf7633";
      place = "16677092947899575199";
      home = 2;
      ip = "10.2.0.11";
    };
    b2 = {
      seed = "14";
      key = "20828bf5c5bdcacb684863336c202fb5599da48be5596615742170705beca9f7";
      place = "16222187508648577208";
      home = 2;
      ip = "10.2.0.12";
    };
  };
  cloudIp = home: "10.${toString home}.0.100";
  worker = home: "http://${cloudIp home}:8787";
  region = home: "region${toString home}";
  homeName = home: "home${toString home}";
  service = pkgs.runCommand "storage-service" { } ''
    mkdir -p $out
    cp ${../../workers/storage/worker.js} $out/worker.js
    cp ${../../workers/storage/local.mjs} $out/local.mjs
    cp ${../../workers/storage/serve.mjs} $out/serve.mjs
  '';
  package = self.packages.${pkgs.stdenv.hostPlatform.system}.storage;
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
  box =
    name: b:
    { pkgs, ... }:
    {
      imports = [
        ../../nix/storage
        (address b.ip b.home)
      ];
      virtualisation.memorySize = 512;
      environment.systemPackages = [ pkgs.python3 ];
      commonty.storage = {
        enable = true;
        inherit package;
        owner = fixture.owner;
        region = region b.home;
        home = homeName b.home;
        inherit name;
        worker = worker b.home;
        workerKey = fixture.receipt.key;
        keyFile = "/var/lib/storage-key/box.key";
        repairEvery = 5;
        # a quarter hour of silence is 15 seconds here
        timeScale = 60;
        peers = lib.mapAttrsToList (n: p: {
          inherit (p) key;
          name = n;
          region = region p.home;
          home = homeName p.home;
          addrs = lib.optional (p.home == b.home) "http://${p.ip}:7480";
        }) (lib.filterAttrs (n: _: n != name) boxes);
      };
      # the test's own key, put in place before the server starts
      systemd.services.commonty-storage.serviceConfig.ExecStartPre =
        "+${pkgs.writeShellScript "box-key" ''
          ${pkgs.coreutils}/bin/install -d -o commonty-storage -m 700 /var/lib/storage-key
          printf '${lib.concatStrings (lib.replicate 32 "\\x${b.seed}")}' > /var/lib/storage-key/box.key
          ${pkgs.coreutils}/bin/chown commonty-storage /var/lib/storage-key/box.key
          ${pkgs.coreutils}/bin/chmod 600 /var/lib/storage-key/box.key
        ''}";
    };
in
{
  nodes = lib.mapAttrs box boxes // {
    cloud = {
      virtualisation.memorySize = 768;
      virtualisation.vlans = [
        1
        2
      ];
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
      networking.firewall.allowedTCPPorts = [ 8787 ];
      systemd.services.storage-worker = {
        wantedBy = [ "multi-user.target" ];
        environment = {
          OWNER = fixture.owner;
          BOXES = builtins.toJSON (
            lib.mapAttrs' (
              n: b:
              lib.nameValuePair b.key {
                name = n;
                inherit (b) place;
              }
            ) boxes
          );
          WORKER_SEED = fixture.receipt.seed;
          WORKER_KEY = fixture.receipt.key;
          FROM = "storage@example.org";
          TO = "me@example.org";
          MAILBOX = "/tmp/mailbox";
          CHECK_EVERY = "100000";
          PORT = "8787";
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${service}/serve.mjs";
      };
    };
    laptop = {
      imports = [ (address "10.1.0.20" 1) ];
      virtualisation.memorySize = 1024;
      environment.systemPackages = [ package ];
    };
  };
  passthru.scriptEnv = {
    inherit (fixture) recovery;
    boxes = lib.mapAttrs (n: b: {
      inherit (b) key home ip;
      region = region b.home;
      homeName = homeName b.home;
    }) boxes;
    relay = worker 1;
  };
}
