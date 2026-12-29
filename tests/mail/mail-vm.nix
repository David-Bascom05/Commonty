# The mail Worker "outside" (served by node, as Cloudflare would run it) and
# a box: a message arrives for a member, is sealed in the hold, the box takes
# it into the member's space and the hold drops it. The box holds only sealed
# bytes; the member's key opens them.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  service = pkgs.runCommand "mail-service" { } ''
    mkdir -p $out
    cp ${../../workers/mail/worker.js} $out/worker.js
    cp ${../../workers/mail/push.js} $out/push.js
    cp ${../../workers/mail/away.js} $out/away.js
    cp ${../../workers/mail/outside.js} $out/outside.js
    cp ${../../workers/mail/arc.js} $out/arc.js
    cp ${../../workers/mail/local.mjs} $out/local.mjs
    cp ${../../workers/mail/relay.mjs} $out/relay.mjs
    cp ${../../workers/mail/serve.mjs} $out/serve.mjs
    cp ${./helper.mjs} $out/helper.mjs
  '';
  mail = pkgs.callPackage ../../core/mail/package.nix { };
  rep = n: s: lib.concatStrings (lib.genList (_: s) n);
in
{
  name = "mail-vm";
  passthru.scriptEnv = {
    service = "${service}";
    account = rep 32 "a1";
    space = rep 32 "bb";
  };
  nodes = {
    cloud = {
      virtualisation.memorySize = 1024;
      networking.firewall.allowedTCPPorts = [ 8790 ];
      environment.systemPackages = [
        pkgs.nodejs
        pkgs.curl
      ];
      systemd.services.mail-worker = {
        wantedBy = [ "multi-user.target" ];
        environment = {
          DOMAIN = "commonty.org";
          # helper.mjs's test keys: names seed 01.., the hold's 03..
          NAMES_KEY = "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c";
          WORKER_SEED = rep 32 "03";
          WORKER_KEY = "ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1";
          PORT = "8790";
          TEST_EMAIL = "1";
          # no DNS here: sender checks stay unverified, as they must without Cloudflare's key
          DOH = "http://127.0.0.1:9";
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${service}/serve.mjs";
      };
    };
    box = {
      virtualisation.memorySize = 768;
      environment.systemPackages = [ mail ];
      environment.etc."commonty-mail/box.json".text = builtins.toJSON {
        worker = "http://cloud:8790";
        data = "/var/lib/box/store";
        key_file = "/var/lib/box/key";
        accounts_file = "/var/lib/box/accounts";
        every = 2;
      };
      systemd.services.commonty-mail = {
        environment.COMMONTY_MAIL_BOX_CONFIG = "/etc/commonty-mail/box.json";
        serviceConfig.ExecStart = "${mail}/bin/commonty-mail-box serve";
      };
    };
  };
}
