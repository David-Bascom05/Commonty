# A game server's VM with the runner and a stand-in game: the runner
# installs it with its egg's script, rewrites its config file, starts it,
# sees it ready, takes a command down its console, saves its world, and
# stops it the egg's way. Nothing comes from Steam: the image's runtimes
# (SteamCMD, Wine, Java) are left out here.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  catalogue = builtins.fromJSON (builtins.readFile ../../core/games/core/src/catalogue.json);
  minecraft = builtins.head (builtins.filter (g: g.id == "minecraft") catalogue.games);
  game = minecraft // {
    recipe = {
      install = "mkdir -p world && echo hello > world/index.html";
      startup = "echo booting; python3 -m http.server {{SERVER_PORT}} --directory world >/dev/null 2>&1 & echo '== up'; while read l; do case \"$l\" in save) echo saved;; list) echo 'There are 0 of a max of 5 players online:';; stop) kill %1; exit 0;; *) echo \"said $l\";; esac; done";
      ready = "== up";
      stop = "stop";
      files."server.properties" = {
        parser = "properties";
        find.motd = "{{server.build.env.MOTD}}";
      };
    };
    ports.SERVER_PORT = 8080;
    rcon = null;
    world = [ "world" ];
    commands = {
      save = "save";
      saved = "saved";
      list = "list";
    };
  };
  spec = pkgs.writeText "spec.json" (
    builtins.toJSON {
      inherit game;
      env = {
        SERVER_PORT = "8080";
        MOTD = "hello; touch /tmp/owned";
      };
      memory_mib = 512;
    }
  );
in
{
  name = "games-vm";
  nodes.game = {
    imports = [ ../../core/games/guest.nix ];
    commonty.gameGuest.runtimes = false;
    virtualisation.memorySize = 1024;
    systemd.tmpfiles.rules = [ "C /run/commonty-game/spec.json 0640 container container - ${spec}" ];
  };
}
