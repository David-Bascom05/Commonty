{
  inputs,
  self,
  pkgs,
}:
let
  # a test is <name>.nix (the machines) and <name>.py (what happens to them)
  # values the Nix side computed reach the script as one name, `nix`; tests
  # that install a box start with the shared helpers
  vm =
    name:
    {
      helpers ? [ ],
      # seconds: no test is worth waiting longer for
      timeout ? 1200,
    }:
    pkgs.testers.runNixOSTest (
      { config, ... }:
      {
        inherit name;
        globalTimeout = timeout;
        node.specialArgs = { inherit inputs; };
        imports = [ (import ./${name}.nix { inherit inputs self; }) ];
        testScript =
          "nix = ${builtins.toJSON (config.passthru.scriptEnv or { })}\n"
          + pkgs.lib.concatMapStrings builtins.readFile helpers
          + builtins.readFile ./${name}.py;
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
in
{
  # the scripts no build step already lints
  scripts = pkgs.runCommand "scripts" { nativeBuildInputs = [ pkgs.shellcheck ]; } ''
    cat ${../nix/modules/unlock/lib.sh} ${../nix/modules/unlock/boot.sh} > unlock-boot.sh
    shellcheck --shell=bash -e SC2154,SC2153 unlock-boot.sh
    shellcheck --shell=sh -e SC2012 ${../cli/src/probe.sh}
    touch $out
  '';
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
        cp ${../workers/unlock/worker.js} worker.js
        cp ${../workers/unlock/worker.test.mjs} worker.test.mjs
        HOME=$TMPDIR node --test worker.test.mjs
        touch $out
      '';

  access = vm "access" { };
  secrets = vm "secrets" { };
  install = vm "install" { helpers = [ ./lib/installed.py ]; };
  unlock = vm "unlock" { helpers = [ ./lib/installed.py ]; };
  releases = vm "releases" {
    helpers = [ ./lib/installed.py ];
    # a dozen releases, and several restarts for each that goes wrong
    timeout = 2400;
  };
}
