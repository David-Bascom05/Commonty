# Sites' servers on a box (os/services/sites/servers.nix), each in a real VM of
# its own. The box is a container on the test's host, so its VMs run on the
# host's KVM (tests/lib/box-container.nix). The sites program's side is played
# by the test, to say what no program would; then a site is served by the code
# of the program itself, confined as it is.
_:
{ pkgs, ... }:
{
  containers.box = { config, ... }: {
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
      environment.systemPackages = [
        pkgs.python3
        pkgs.curl
      ];
      environment.etc."site-files/about.html".text = "a file";
      environment.etc."site-servers.json".text = builtins.toJSON config.commonty.sites.servers.asked;
      # started once the test has packed the server
      systemd.services.site.serviceConfig = {
        ExecStart = "${
          pkgs.callPackage ../../core/sites/package.nix { testing = true; }
        }/bin/commonty-test-site /etc/site-files 127.0.0.1:7497 server=/etc/site-server.tar.gz /etc/site-servers.json";
        # as os/services/sites has it
        User = "commonty-sites";
        Group = "commonty-sites";
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateUsers = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
        ];
        RestrictNamespaces = true;
        MemoryDenyWriteExecute = true;
        CapabilityBoundingSet = "";
      };
    };
  };
}
