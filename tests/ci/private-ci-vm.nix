# A private job carried as the owner's app sends it (docs/design/ci.md,
# Carrying a private job): the app's side seals it to this box and puts it in
# the owner's space of a store, the box's agent takes it from there, the
# installed executor runs it in a VM beside the box, and the agent puts the sealed
# results back for the app to open. The controller's notices are tested in
# core/control/worker; here the notice goes straight to the agent.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  agent = self.packages.${pkgs.stdenv.hostPlatform.system}.control-agent;
in
{
  imports = [ (import ./ci-vm.nix { inherit inputs self; }) ];
  name = lib.mkForce "private-ci-vm";
  containers.box.environment.systemPackages = [ agent ];
}
