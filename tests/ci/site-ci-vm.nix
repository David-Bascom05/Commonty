# A site's own build in CI's VM (docs/design/sites.md, From a push to a page):
# the guide's example repository with the workflow the app writes for it, sent
# as private-ci-vm sends a job of the owner's. The box serves sites itself:
# their firewall, accounts and settings stand beside CI's. Their programs do
# not run here, as the store wants a TPM, which a container has not (they run
# in tests/sites).
{ inputs, self }:
{ lib, ... }:
let
  fixture = lib.importJSON ../../workers/storage/fixture.json;
in
{
  imports = [ (import ./private-ci-vm.nix { inherit inputs self; }) ];
  name = lib.mkOverride 40 "site-ci-vm";
  containers.box =
    { ... }:
    {
      imports = [
        ../../os/services/storage
        ../../os/services/sites
      ];
      # what os/base/options.nix gives a box from the fleet's file
      options.commonty.fleet = lib.mkOption { type = lib.types.attrs; };
      config = {
        commonty.fleet = {
          usersOwner = fixture.owner;
          adminKeys = [ ];
          usersUrl = "https://users.test";
          usersNamesKey = fixture.owner;
        };
        commonty.storage = {
          enable = true;
          transport = true;
          name = "box";
          region = "test";
          home = "test";
          usersOwner = fixture.owner;
        };
        commonty.sites = {
          enable = true;
          domain = "sites.example";
        };
        systemd.services = lib.genAttrs [
          "commonty-retention"
          "commonty-retention-custodian"
          "commonty-storage"
          "commonty-sites"
        ] (_: { wantedBy = lib.mkForce [ ]; });
        systemd.timers.commonty-retention-snapshots.wantedBy = lib.mkForce [ ];
      };
    };
}
