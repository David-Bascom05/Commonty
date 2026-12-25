# The tests of one box release, on exactly that commit's tree (`new`) and, for
# the update to it, the released one's (`old`)
let
  at = rev: builtins.getFlake "git+file://${toString ../..}?shallow=1&rev=${rev}";
  new = at "bff5fbd3c35b10f266e98bc06af886c18f97d6ca";
  old = at "302794400baac32168fbb350642fe3d4c8d29245";
  main = at "6c1e67d3d80e3b1a2447f986cd5353030c35afb0";
  system = "x86_64-linux";
  inherit (old.inputs.nixpkgs) lib;
  # a box installed from `old`, whose releases are `new`'s
  updated =
    check:
    let
      systems = removeAttrs new.checks.${system}.${check}.config.passthru.systems [ "installed" ] // {
        # what the box runs before, as a release to go back to
        released = old.checks.${system}.${check}.config.passthru.systems.good;
      };
    in
    old.checks.${system}.${check}.extend {
      modules = [
        (
          { config, ... }:
          {
            nodes.worker.virtualisation.additionalPaths = lib.attrValues systems;
            # its own script and values, but for the releases it takes
            testScript =
              let
                script = old.checks.${system}.${check}.config.testScript;
                theirs = builtins.toJSON config.passthru.scriptEnv.releases;
              in
              assert lib.hasInfix (builtins.unsafeDiscardStringContext theirs) (
                builtins.unsafeDiscardStringContext script
              );
              lib.mkForce (back.${check} (
                builtins.replaceStrings [ theirs ] [ (builtins.toJSON (builtins.toJSON systems)) ] script
              ));
            globalTimeout = lib.mkForce 3600;
          }
        )
      ];
    };
  # `text` once in `script`, with `more` before or after it
  beside =
    text: put: script:
    assert builtins.length (lib.splitString text script) == 2;
    builtins.replaceStrings [ text ] [ (put text) ] script;
  # and back again, which the tests of one release have no reason to do
  back = {
    releases-switch =
      script:
      beside ''assert state()["failed"] == [], state()'' (_: ''assert state()["failed"] == [undone], state()'') (
        beside ''with subtest("a signed release is tried and kept, without a restart"):'' (
          t: builtins.readFile ./back-unhealthy.py + t
        ) (beside ''with subtest("a commit GitHub has not passed is not signed"):'' (t: builtins.readFile ./back-switch.py + t) script)
      );
    releases-restart = script: script + "\n" + builtins.readFile ./back-restart.py;
  };
  room-load =
    release:
    release.checks.${system}.storage-boxes.extend {
    modules = [
      (
        { config, ... }:
        let
          capability = import "${release}/os/services/compute/capability.nix" { inherit lib; };
          # as an 8 GB box reports itself
          memoryGiB = 7;
          room = capability.capacity {
            cpus = 2;
            inherit memoryGiB;
          };
        in
        {
          name = lib.mkForce "room-load";
          globalTimeout = lib.mkForce 2400;
          nodes =
            lib.genAttrs [ "a1" "a2" "b1" "b2" ] (_: {
              virtualisation.emptyDiskImages = lib.mkForce [ 8192 ];
            })
            // {
              a1 =
                { pkgs, ... }:
                {
                  virtualisation.emptyDiskImages = lib.mkForce [ 8192 ];
                  virtualisation.memorySize = lib.mkForce (memoryGiB * 1024);
                  # the host cores it has to itself (room-load.py)
                  virtualisation.cores = 2;
                  # the ZFS cache such a box has (os/base/system/memory.nix), not the tests'
                  boot.kernelParams = lib.mkAfter [
                    "zfs.zfs_arc_min=234881024"
                    "zfs.zfs_arc_max=469762048"
                  ];
                  environment.etc."computer.py".source = ./computer.py;
                };
              cloud = {
                virtualisation.memorySize = lib.mkForce 1024;
                # it stands in for a Worker, which has no such table to fill
                boot.kernelModules = [ "nf_conntrack" ];
                boot.kernel.sysctl."net.netfilter.nf_conntrack_max" = 262144;
              };
              laptop = {
                virtualisation.memorySize = lib.mkForce 1536;
                virtualisation.cores = 2;
                environment.etc."load.py".source = ./load.py;
                environment.systemPackages = [ new.inputs.nixpkgs.legacyPackages.${system}.python3 ];
              };
            };
          testScript = lib.mkForce (
            "nix = ${
              builtins.toJSON (
                {
                  protects = "";
                  inherit room;
                }
                // config.passthru.scriptEnv
              )
            }\n"
            + builtins.readFile ./room-load.py
          );
        }
      )
    ];
  };
  sends =
    release: repair:
    (room-load release).extend {
      modules = [
        (
          { config, ... }:
          {
            name = lib.mkOverride 40 "sends-${toString repair}";
            nodes =
              lib.genAttrs [ "a1" "a2" "b1" "b2" ] (_: {
                commonty.storage.repairEvery = lib.mkOverride 40 repair;
              })
              // {
                laptop.environment.etc."sends-load.py".source = ./sends-load.py;
              };
            testScript = lib.mkOverride 40 (
              "nix = ${
                builtins.toJSON (
                  {
                    protects = "";
                    repair = toString repair;
                    room = { };
                  }
                  // config.passthru.scriptEnv
                )
              }\n"
              + builtins.head (lib.splitString "# one device's whole round" (builtins.readFile ./room-load.py))
              + builtins.readFile ./sends.py
            );
          }
        )
      ];
    };
in
{
  # a computer started by the released one, once the box runs the new one
  compute-over =
    let
      check = new.checks.${system}.compute-boot;
      theirs = lib.splitString ''with subtest("the seed: '' check.config.testScript;
      released = old.checks.${system}.compute-boot.config.containers.box.commonty.compute.package;
    in
    assert builtins.length theirs == 2;
    check.extend {
      modules = [
        {
          name = lib.mkForce "compute-over";
          testScript = lib.mkForce (
            beside "box.wait_for_open_port(8080)" (
              t: "${t}\nimport time\nOLD = \"${released}/bin/commonty-compute-box\"\n${builtins.readFile ./over-old.py}"
            ) (builtins.head theirs)
            + builtins.readFile ./over-new.py
          );
        }
      ];
    };
  inherit (new.checks.${system})
    memory-vm
    compute-boot
    compute-egress
    compute-storage
    games-vm
    ;
  releases-restart = updated "releases-restart";
  releases-switch = updated "releases-switch";
  room-load = room-load new;
  # each on 0.47 itself and on main
  sends-released = sends old 1000000;
  sends-main = sends main 1000000;
  sends-main-300 = sends main 300;
}
