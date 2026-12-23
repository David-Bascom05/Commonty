# The Ubuntu image's root, booted as a plain machine: the engine wrapper enters
# it and a job's steps see Ubuntu and GitHub's tools (core/ci/images/ubuntu.nix)
{ inputs, self }:
{ lib, ... }:
{
  # the image sets nixpkgs.config (unfree, the Android licence), which a
  # test's read-only nixpkgs refuses
  node.pkgsReadOnly = false;
  nodes.guest = {
    imports = [ ../../core/ci/images/ubuntu.nix ];
    # driven by the test, not by a job request
    systemd.services.commonty-ci-guest.enable = lib.mkForce false;
    virtualisation.memorySize = 3072;
    virtualisation.diskSize = 8192;
  };
}
