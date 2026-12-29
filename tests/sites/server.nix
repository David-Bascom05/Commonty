# Sites' servers on a box (os/services/sites/servers.nix), each in a real VM of
# its own. The box is a container on the test's host, so its VMs run on the
# host's KVM (tests/lib/box-container.nix). The sites program's side is played
# by the test: the program does not ask for servers yet.
_:
{ pkgs, ... }:
{
  containers.box = {
    imports = [
      ../../os/services/sites/servers.nix
      ../lib/box-container.nix
    ];
    options.commonty.sites.package = pkgs.lib.mkOption {
      default = pkgs.callPackage ../../core/sites/package.nix { forBox = true; };
    };
    config = {
      commonty.sites.servers = {
        enable = true;
        # and as many again that are ending: two run, a third is refused
        atOnce = 1;
      };
      users.users.commonty-sites = {
        isSystemUser = true;
        group = "commonty-sites";
      };
      users.groups.commonty-sites = { };
      environment.systemPackages = [ pkgs.python3 ];
    };
  };
}
