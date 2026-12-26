# Boxes of the release before beside boxes of this release, under the released
# storage Worker and under this one (docs/design/addresses.md, Mixed releases;
# tests/storage/mixed.py). The old side is the released code itself: its
# modules, its programs and its worker.js, at the tag (flake.nix, released)
{ inputs, self }:
{ pkgs, lib, ... }@machine:
let
  # each a fleet of its own on GitHub (.github/vm-plan.py); whole, one after
  # another with the same fleet
  parts = [
    "released-worker"
    "this-worker"
    "updates"
  ];
in
lib.recursiveUpdate (import ./storage.nix {
  inherit inputs self;
  flat = true;
  # boxes that join one after another know each other within the test
  listEvery = 60;
  older = [
    "a1"
    "b2"
  ];
} machine) {
  passthru = {
    inherit parts;
    scriptEnv.parts = builtins.toJSON parts;
  };
}
