# What a VM test's machines need that nixpkgs' cache has not, takes a minute
# or more to build, and changes only with flake.lock or a pin: main keeps it for
# every run (.github/workflows/kept.yml)
flake:
let
  box = (builtins.head (builtins.attrValues flake.nixosConfigurations)).config;
in
[
  box.boot.kernelPackages.${box.boot.zfs.package.kernelModuleAttribute}
  box.boot.lanzaboote.package
  box.sops.package
  # the CI engine, for the CI tests' guests and os.yml's engine job
  (flake.inputs.nixpkgs.legacyPackages.x86_64-linux.callPackage ../core/ci/engine.nix { })
]
