# What a CI job can reach from inside its VM (docs/design/ci.md, What a job
# can reach): ci-egress's box, home and internet, and a job that looks around
{ inputs, self, engine ? "cloud-hypervisor" }:
{ lib, ... }:
{
  imports = [ (import ./ci-egress.nix { inherit inputs self engine; }) ];
  name = lib.mkOverride 40 (if engine == "qemu" then "ci-reach-qemu" else "ci-reach");
}
