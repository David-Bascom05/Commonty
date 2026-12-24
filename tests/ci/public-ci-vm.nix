# A public job carried end to end (docs/design/ci.md, Carrying a public
# job): a device publishes a public repository into the box's store; the
# controller (the real engine and a names log, served by the fixture) places
# the device's job on the box, which no one claimed; the device seals the
# deliveries to the box with the controller's permits and puts them in its
# own space in the box's store; the box's agent takes the notice, bundles the
# repository at the commit from the signed tips, the installed executor runs
# it in a VM beside the box, and the results and the box's signed check go back
# through the store for the device to open.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  system = pkgs.stdenv.hostPlatform.system;
  agent = self.packages.${system}.control-agent;
  device = self.packages.${system}.git-testing;
  gitBox = self.packages.${system}.git-box;
  storage = self.packages.${system}.storage;
in
{
  imports = [ (import ./ci-vm.nix { inherit inputs self; }) ];
  name = lib.mkForce "public-ci-vm";
  containers.box.environment.systemPackages = [ agent device gitBox storage
    (pkgs.callPackage ../../core/ci/package.nix { publicTesting = true; }) ];
  containers.box.environment.variables.COMMONTY_GIT_BOX = lib.getExe gitBox;
}
