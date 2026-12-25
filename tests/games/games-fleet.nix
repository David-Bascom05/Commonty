# A game server from end to end (docs/design/games.md): the app's own
# commands, the controller, two boxes' compute code and the game's runner,
# with a small game. A second person joins it and changes the world; it is
# stopped, its box has no room any more, it moves to the other box and the
# change is there. The harness is app/games/examples/fleet_e2e.rs: it stands in
# for QEMU, so this needs no KVM inside the VM (the runner inside a real
# guest is the games-vm test's).
{ inputs, self }:
{ pkgs, ... }:
let
  harness = pkgs.callPackage ../../app/package.nix { fleetE2e = true; };
in
{
  name = "games-fleet";
  nodes.box = {
    environment.systemPackages = [
      harness
      pkgs.python3
    ];
    virtualisation.memorySize = 1536;
  };
}
