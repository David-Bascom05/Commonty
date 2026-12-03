# The unlock service, run here from its own code, on a machine that is also the
# house's router: the box gets its address from here, whatever it is
{ pkgs, ... }:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  service = pkgs.runCommand "unlock-service" { } ''
    mkdir $out
    cp ${../../workers/unlock/worker.js} $out/worker.js
    cp ${../../workers/unlock/serve.mjs} $out/serve.mjs
  '';
in
{
  networking = {
    firewall.enable = false;
    interfaces.eth1.ipv4.addresses = pkgs.lib.mkForce [
      {
        address = "192.168.1.250";
        prefixLength = 24;
      }
    ];
  };
  services.dnsmasq = {
    enable = true;
    resolveLocalQueries = false;
    settings = {
      interface = "eth1";
      bind-interfaces = true;
      port = 0;
      dhcp-range = "192.168.1.100,192.168.1.150,1h";
      dhcp-authoritative = true;
    };
  };
  systemd.services.unlock = {
    wantedBy = [ "multi-user.target" ];
    environment = {
      ADMIN_KEYS = keys.snakeOilEd25519PublicKey;
      # what Cloudflare would see as the house's address, when a test moves it
      PUBLIC_IP = "/run/public-ip";
      # kept, so that a test can start from a box another enrolled
      STATE_FILE = "/var/lib/unlock/state.json";
    };
    serviceConfig = {
      ExecStart = "${pkgs.nodejs}/bin/node ${service}/serve.mjs";
      StateDirectory = "unlock";
    };
  };
}
