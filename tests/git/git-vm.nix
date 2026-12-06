# A box serving a public repository and a machine with no account cloning
# it over HTTP. The owner's device publishes into the box's store (a
# directory box, on the box itself); the box's git service serves only the
# tips the owner's device signed, and keeps serving the newest after a
# record is taken from its store. A Git LFS file in a public repository is
# cloned with stock git-lfs over the box's batch API.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  system = pkgs.stdenv.hostPlatform.system;
  device = self.packages.${system}.git-testing;
  box = self.packages.${system}.git-box;
  storage = self.packages.${system}.storage;
in
{
  name = "git-vm";
  nodes = {
    box = {
      virtualisation.memorySize = 1536;
      networking.firewall.allowedTCPPorts = [ 7490 ];
      environment.systemPackages = [
        pkgs.git
        pkgs.git-lfs
        device
        storage
        pkgs.curl
        pkgs.jq
      ];
      environment.etc."commonty-git/box.json".text = builtins.toJSON {
        data = "/var/lib/store";
        state = "/var/lib/commonty-git";
        listen = "0.0.0.0:7490";
        public_url = "http://box:7490";
        names_file = "/var/lib/names";
        every = 2;
      };
      systemd.services.commonty-git = {
        environment.COMMONTY_GIT_BOX_CONFIG = "/etc/commonty-git/box.json";
        serviceConfig = {
          ExecStart = "${lib.getExe box} serve";
          StateDirectory = "commonty-git";
          ProtectSystem = "strict";
          ReadOnlyPaths = [ "/var/lib/store" ];
          PrivateTmp = true;
          NoNewPrivileges = true;
          MemoryDenyWriteExecute = true;
        };
      };
    };
    client = {
      virtualisation.memorySize = 768;
      environment.systemPackages = [
        pkgs.git
        pkgs.git-lfs
        pkgs.curl
        pkgs.jq
      ];
    };
  };
}
