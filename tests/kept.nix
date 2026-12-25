# What a VM test's machines need that nixpkgs' cache has not, takes a minute
# or more to build, and changes only with flake.lock: main keeps it for every
# run (.github/workflows/kept.yml)
flake:
let
  box = (builtins.head (builtins.attrValues flake.nixosConfigurations)).config;
in
[
  box.boot.kernelPackages.${box.boot.zfs.package.kernelModuleAttribute}
  box.boot.lanzaboote.package
  box.sops.package
]
