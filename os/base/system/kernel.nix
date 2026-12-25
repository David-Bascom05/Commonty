# The kernel of a box, its installer, its guests (CI jobs, members' computers,
# game servers) and the tests' machines. Before 6.18.53, two modules loaded at
# the same moment could crash it, as every boot does (CVE-2026-97942). It is
# taken built from a newer nixpkgs; its ZFS module is made from the ZFS the
# tools are
{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:
let
  kernel = config.boot.kernelPackages.kernel.version;
  module = config.boot.kernelPackages.${pkgs.zfs.kernelModuleAttribute}.version;
in
{
  boot.kernelPackages = pkgs.linuxPackagesFor inputs.kernel.legacyPackages.${pkgs.stdenv.hostPlatform.system}.linux_6_18;
  assertions = [
    {
      assertion = lib.versionAtLeast kernel "6.18.53";
      message = "the kernel is ${kernel}: before 6.18.53 it can crash as it loads modules (CVE-2026-97942)";
    }
    {
      assertion = lib.hasPrefix config.boot.zfs.package.version module;
      message = "the kernel's ZFS is ${module}, the tools' ${config.boot.zfs.package.version}";
    }
  ];
}
