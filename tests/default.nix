{
  inputs,
  self,
  pkgs,
}:
let
  # a test is <area>/<name>.nix (the machines) and <area>/<name>.py (what
  # happens to them)
  # values the Nix side computed reach the script as one name, `nix`; tests
  # that install a box start with the shared helpers
  vm =
    area: name:
    {
      helpers ? [ ],
      # seconds: no test is worth waiting longer for
      timeout ? 600,
      # more values for the script's `nix`
      env ? { },
    }:
    pkgs.testers.runNixOSTest (
      { config, ... }:
      {
        inherit name;
        globalTimeout = timeout;
        node.specialArgs = { inherit inputs; };
        imports = [ (import ./${area}/${name}.nix { inherit inputs self; }) ];
        testScript =
          "nix = ${builtins.toJSON ((config.passthru.scriptEnv or { }) // env)}\n"
          + pkgs.lib.concatMapStrings builtins.readFile helpers
          + builtins.readFile ./${area}/${name}.py;
        defaults.virtualisation.restrictNetwork = true;
      }
    );
  # a box of each architecture must at least evaluate, whichever machine
  # checks; one is only supported once it has run (docs/design/os.md)
  evaluates =
    system:
    (self.lib.mkBox {
      name = "box";
      fleet = {
        adminKeys = [ "ssh-ed25519 AAAA test" ];
        unlockUrl = "https://unlock.invalid";
        recoveryRecipient = "age1test";
        releaseSources = [ "https://releases.invalid" ];
        releaseCaches = [ "https://cache.invalid" ];
        releaseKeys = [ "ssh-ed25519 AAAA test" ];
      };
      facts = {
        inherit system;
        hostId = "8425e349";
        disks = {
          system = [ "/dev/disk/by-id/a" ];
          data = [ ];
        };
        initrdModules = [ ];
      };
    }).config.system.build.toplevel.drvPath;
  # the box's storage settings, for a fleet with or without an owner
  storageOf =
    fleet: facts:
    (self.lib.mkBox {
      name = "box";
      fleet = {
        adminKeys = [ "ssh-ed25519 AAAA test" ];
        unlockUrl = "https://unlock.invalid";
        recoveryRecipient = "age1test";
      }
      // fleet;
      facts = {
        system = "x86_64-linux";
        hostId = "8425e349";
        disks = {
          system = [ "/dev/disk/by-id/a" ];
          data = [ ];
        };
        initrdModules = [ ];
      }
      // facts;
    }).config.commonty.storage;
  # installing and enrolling a box takes minutes: done once, and kept
  enrolled = vm "install" "enrolled" {
    helpers = [
      ./lib/installed.py
      ./lib/restore.py
    ];
    timeout = 900;
  };
  fromEnrolled =
    area: name: more:
    vm area name {
      # several restarts each
      timeout = 1200;
      helpers = [
        ./lib/installed.py
        ./lib/restore.py
      ]
      ++ more;
      env.fixture = "${enrolled}";
    };
in
{
  # the scripts no build step already lints
  scripts = pkgs.runCommand "scripts" { nativeBuildInputs = [ pkgs.shellcheck ]; } ''
    cat ${../nix/disks/unlock/lib.sh} ${../nix/disks/unlock/boot.sh} > unlock-boot.sh
    shellcheck --shell=bash -e SC2154,SC2153 unlock-boot.sh
    shellcheck --shell=sh -e SC2012 ${../cli/src/install/probe.sh}
    touch $out
  '';
  # a box keeps the owner's files only once both the fleet and its facts say so
  storage-config =
    let
      service = {
        storageOwner = "1111111111111111111111111111111111111111111111111111111111111111";
        storageUrl = "https://storage.invalid";
        storageWorkerKey = "2222222222222222222222222222222222222222222222222222222222222222";
      };
      place.storage = {
        region = "us-east";
        home = "house";
      };
      on = storageOf service place;
    in
    assert !(storageOf { } place).enable;
    assert !(storageOf service { }).enable;
    assert on.enable && on.owner == service.storageOwner;
    assert on.worker == service.storageUrl && on.relay == service.storageUrl;
    assert on.workerKey == service.storageWorkerKey && on.checkers == [ service.storageWorkerKey ];
    assert on.region == "us-east" && on.home == "house" && on.dataDir == "/data/storage";
    pkgs.writeText "storage-config" "ok";

  arm = pkgs.writeText "arm-evaluates" (
    builtins.unsafeDiscardStringContext (evaluates "aarch64-linux")
  );

  # the unlock service, with signatures made by ssh-keygen itself
  worker =
    pkgs.runCommand "unlock-worker-test"
      {
        nativeBuildInputs = [
          pkgs.openssh
          pkgs.nodejs
        ];
      }
      ''
        mkdir unlock alerts storage
        cp ${../workers/storage/worker.js} storage/worker.js
        cp ${../workers/storage/local.mjs} storage/local.mjs
        cp ${../workers/storage/fixture.json} storage/fixture.json
        cp ${../workers/storage/worker.test.mjs} storage/worker.test.mjs
        cp ${../workers/unlock/worker.js} unlock/worker.js
        cp ${../workers/unlock/worker.test.mjs} unlock/worker.test.mjs
        cp ${../workers/alerts/worker.js} alerts/worker.js
        cp ${../workers/alerts/local.mjs} alerts/local.mjs
        cp ${../workers/alerts/worker.test.mjs} alerts/worker.test.mjs
        HOME=$TMPDIR node --test unlock/worker.test.mjs alerts/worker.test.mjs storage/worker.test.mjs
        touch $out
      '';

  # the storage layer's unit, property, crash and simulation tests
  storage = pkgs.callPackage ../storage/package.nix { runTests = true; };

  # the admin's command and the box agent: their unit tests
  cli = pkgs.callPackage ../cli/package.nix { runTests = true; };

  # Cargo.nix matches Cargo.lock in both workspaces (else: nix run .#cargo-nix)
  cargo-nix =
    let
      rust = import ../nix/rust.nix {
        inherit pkgs;
        inherit (pkgs) lib;
      };
      stale = rust.stale ../cli/Cargo.nix ../cli/Cargo.lock ++ rust.stale ../storage/Cargo.nix ../storage/Cargo.lock;
    in
    if stale == [ ] then
      pkgs.runCommand "cargo-nix-current" { } "touch $out"
    else
      throw "Cargo.nix is behind Cargo.lock (run: nix run .#cargo-nix): ${toString stale}";

  # boxes in two homes, a laptop and the storage Worker: files kept, repaired, checked
  storage-boxes = vm "storage" "storage" { timeout = 1200; };

  access = vm "access" "access" { };
  secrets = vm "access" "secrets" { };
  install = vm "install" "install" { helpers = [ ./lib/installed.py ]; };
  inherit enrolled;
  # one command, from a booted stick to a proven box
  whole = vm "install" "whole" {
    helpers = [ ./lib/installed.py ];
    timeout = 900;
  };
  # enrolled and restarted on a TPM with only the older measurements
  sha1 = vm "install" "sha1" {
    helpers = [ ./lib/installed.py ];
    timeout = 900;
  };
  alerts = fromEnrolled "alerts" "alerts" [ ];
  unlock = fromEnrolled "disks" "unlock" [ ];
  releases-switch = fromEnrolled "updates" "releases-switch" [ ./updates/releases.py ];
  releases-restart = fromEnrolled "updates" "releases-restart" [ ./updates/releases.py ];
}
