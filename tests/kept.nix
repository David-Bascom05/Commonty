# What main keeps for every run (.github/workflows/kept.yml), in two folders
flake:
let
  pkgs = flake.inputs.nixpkgs.legacyPackages.x86_64-linux;
  box = (builtins.head (builtins.attrValues flake.nixosConfigurations)).config;
in
{
  # what a VM test's machines need that nixpkgs' cache has not, takes a minute
  # or more to build, and changes only with flake.lock
  kept = [
    box.boot.kernelPackages.${box.boot.zfs.package.kernelModuleAttribute}
    box.boot.lanzaboote.package
    box.sops.package
  ];
  # the Maven files of the app for Android: pinned by hash, some hundred
  # downloads, which only app/android/deps.json changes
  maven = [ (pkgs.callPackage ../app/android.nix { }).testDistributor.mitmCache ];
}
