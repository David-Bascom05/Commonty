# The machines of storage.nix (four boxes in two homes, a laptop in the
# first, the storage Worker as the relay), measured instead of broken: a
# plain TCP port on a box in the house for the yardstick, Python on the
# laptop to time it.
{ inputs, self }:
{ pkgs, ... }:
{
  imports = [ (import ./storage.nix { inherit inputs self; }) ];
  nodes.a1.networking.firewall.allowedTCPPorts = [ 7499 ];
  nodes.laptop = {
    environment.systemPackages = [ pkgs.python3 ];
    # a 256 MB file, its copy read back and a device's cache of it
    virtualisation.memorySize = pkgs.lib.mkForce 2048;
    virtualisation.diskSize = 4096;
  };
}
