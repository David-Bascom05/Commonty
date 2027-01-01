# The image for a NAS in Docker on a plain Linux, started with the text the app
# gives a person (docs/design/nas.md): image.py runs nas_image.rs there.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  rust = import ../../core/rust.nix { inherit pkgs lib; };
  images = pkgs.callPackage ../../core/nas/package.nix { };
in
{
  passthru.scriptEnv = {
    image = "${images}/commonty-nas-x86_64.tar.gz";
    tests = "${(rust.workspace { }).workspaceMembers.commonty-storage-net.testPrograms}/tests";
  };
  nodes.machine = {
    virtualisation.docker.enable = true;
    virtualisation.diskSize = 4096;
    virtualisation.memorySize = 2048;
    networking.firewall.enable = false;
  };
}
