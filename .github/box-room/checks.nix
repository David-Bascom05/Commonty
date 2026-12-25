# Storage beside members' computers, on exactly that commit's tree (`rev`)
let
  rev = "27f8472e76f8564ad18d8513d833044bd6512f7d";
  release = builtins.getFlake "git+file://${toString ../..}?shallow=1&rev=${rev}";
  system = "x86_64-linux";
  inherit (release.inputs.nixpkgs) lib;
  room =
    part: repair:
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
            name = lib.mkForce "room-${part}";
            globalTimeout = lib.mkForce 2400;
            nodes =
              lib.genAttrs [ "a1" "a2" "b1" "b2" ] (_: {
                virtualisation.emptyDiskImages = lib.mkForce [ 8192 ];
                commonty.storage.repairEvery = lib.mkForce repair;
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
                  environment.systemPackages = [ release.inputs.nixpkgs.legacyPackages.${system}.python3 ];
                };
              };
            testScript = lib.mkForce (
              "nix = ${
                builtins.toJSON (
                  {
                    protects = "";
                    inherit room part;
                    measured = "storage and the box of ${rev}, with computers and without; repair every ${toString repair} s";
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
in
{
  # a device's round, at the repair of a real box
  room-round = room "round" 300;
  # and a lost box rebuilt, its repair hurried
  room-rebuild = room "rebuild" 5;
  room-bare = room "bare" 5;
}
