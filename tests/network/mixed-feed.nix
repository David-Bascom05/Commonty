# A box of this release linked to a box of the released 0.46 over the feed
# (docs/design/feed.md, records in any order): one machine, the two box
# programs side by side, our relay between them. The new box is told a log page
# far past any log, again and again: early for good and too early to check,
# so not held, and it asks the other for everything again; the
# 0.46 box, which does not know `Again`, closes that link once, and is not
# asked again, so the two keep their link.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  privnet = pkgs.callPackage ../../core/network/package.nix { testing = true; };
  released = pkgs.callPackage "${inputs.released}/core/network/package.nix" { testing = true; };
in
{
  passthru.scriptEnv = {
    new = "${privnet}/bin/commonty-privnet";
    old = "${released}/bin/commonty-privnet";
  };
  nodes.machine = {
    virtualisation.memorySize = 2048;
    networking.firewall.enable = false;
  };
}
