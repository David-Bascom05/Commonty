# The tests of one box release, on exactly that commit's tree (`new`) and, for
# the update to it, the released one's (`old`)
let
  at = rev: builtins.getFlake "git+file://${toString ../..}?shallow=1&rev=${rev}";
  sides = { new = "499a8ddc4fa2fa7e31505c3e05991dc36f2093c1"; old = "302794400baac32168fbb350642fe3d4c8d29245"; };
  first = "print('BOTH SIDES: released ${sides.old}, new ${sides.new}; no client used')\n";
  new = at sides.new;
  old = at sides.old;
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
              lib.mkForce (first + back.${check} (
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
  # 0.47 to the new release and back, each by a restart, the pools read again.
  # Of the releases those tests build, only these two are looked at
  rehearsal =
    let
      theirs = old.checks.${system}.releases-restart;
      systems = {
        inherit (new.checks.${system}.releases-restart.config.passthru.systems) good;
        released = theirs.config.passthru.systems.good;
      };
      two = theirs.extend {
        modules = [
          {
            passthru.scriptEnv = lib.mkForce (
              theirs.config.passthru.scriptEnv // { releases = builtins.toJSON systems; }
            );
            nodes.worker.virtualisation.additionalPaths = lib.mkForce (lib.attrValues systems);
            globalTimeout = lib.mkForce 3600;
          }
        ];
      };
      parts = lib.splitString ''with subtest("no restart while the disks could not be opened again"):'' two.config.testScript;
    in
    assert builtins.length parts == 2;
    two.extend {
      modules = [
        {
          name = lib.mkForce "rehearsal";
          testScript = lib.mkForce (first + builtins.head parts + builtins.readFile ./rehearsal.py);
        }
      ];
    };
  releases-restart = updated "releases-restart";
  releases-switch = updated "releases-switch";
  room-load = new.checks.${system}.storage-boxes.extend {
    modules = [
      (
        { config, ... }:
        let
          capability = import "${new}/os/services/compute/capability.nix" { inherit lib; };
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
}
