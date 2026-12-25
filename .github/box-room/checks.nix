# The tests of one box release, on exactly that commit's tree (`new`) and, for
# the update to it, the released one's (`old`)
let
  at = rev: builtins.getFlake "git+file://${toString ../..}?shallow=1&rev=${rev}";
  new = at "20a92ea605a5c428db27161385f1252b9f49ee60";
  old = at "302794400baac32168fbb350642fe3d4c8d29245";
  system = "x86_64-linux";
  inherit (old.inputs.nixpkgs) lib;
  # a box installed from `old`, whose releases are `new`'s
  updated =
    check:
    let
      systems = removeAttrs new.checks.${system}.${check}.config.passthru.systems [ "installed" ];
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
              lib.mkForce (
                builtins.replaceStrings [ theirs ] [ (builtins.toJSON (builtins.toJSON systems)) ] script
              );
          }
        )
      ];
    };
in
{
  inherit (new.checks.${system})
    memory-vm
    compute-boot
    compute-egress
    compute-storage
    games-vm
    ;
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
