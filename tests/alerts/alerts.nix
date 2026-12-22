{ inputs, self }:
{ pkgs, lib, ... }:
let
  installed = import ../lib/enrolled.nix { inherit inputs self pkgs; };
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  service = pkgs.runCommand "alerts-service" { } ''
    mkdir -p $out/alerts $out/unlock $out/status
    cp ${../../workers/alerts/serving.js} $out/alerts/serving.js
    cp ${../../workers/status/admin.js} $out/status/admin.js
    cp ${../../workers/status/beat.js} $out/status/beat.js
    cp ${../../workers/status/types.js} $out/status/types.js
    cp ${../../workers/alerts/worker.js} $out/alerts/worker.js
    cp ${../../workers/alerts/local.mjs} $out/alerts/local.mjs
    cp ${../../workers/alerts/serve.mjs} $out/alerts/serve.mjs
    cp ${../../workers/unlock/worker.js} $out/unlock/worker.js
  '';
in
{
  nodes = installed.nodes // {
    worker = {
      imports = [ installed.nodes.worker ];
      environment.systemPackages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.commonty ];
      networking.firewall.allowedTCPPorts = [ 8001 ];
      systemd.services.alerts = {
        wantedBy = [ "multi-user.target" ];
        environment = {
          ADMIN_KEYS = keys.snakeOilEd25519PublicKey;
          OWNERS = builtins.toJSON { admin = "me@example.org"; };
          FROM = "alerts@example.org";
          MAILBOX = "/tmp/mailbox";
          # twenty minutes, shortened
          SILENCE = "45";
          # every failing check said at once, and services mailed (by
          # default they wait eight minutes and go only to the app)
          GRACE = "0";
          ALERT_PREFS = builtins.toJSON { service = "email"; };
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${service}/alerts/serve.mjs";
      };
    };
  };
  passthru.scriptEnv = installed.scriptEnv // {
    adminKey = "${keys.snakeOilEd25519PrivateKey}";
  };
}
