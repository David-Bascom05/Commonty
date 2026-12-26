# A site's own build in CI's VM (docs/design/sites.md, From a push to a page):
# the guide's example repository with the workflow the app writes for it, sent
# as private-ci-vm sends a job of the owner's
{ inputs, self }:
{ lib, ... }:
{
  imports = [ (import ./private-ci-vm.nix { inherit inputs self; }) ];
  name = lib.mkOverride 40 "site-ci-vm";
}
