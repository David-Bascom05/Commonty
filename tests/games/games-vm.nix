# A game server's VM with the runner and a stand-in game, driven as the box
# drives it: over the game channel (a virtio-serial port, its host end a
# socket in the test's state directory), the spec first. The runner
# installs the game with its egg's script, rewrites its config file, starts
# it, sees it ready, takes a command down its console, backs its world up,
# hands a backup out and takes it back a piece at a time, rolls back, and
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
      backup_every_secs = 3600;
    }
  );
in
{
  name = "games-vm";
  nodes.game = {
    imports = [ ../../core/games/guest.nix ];
    commonty.gameGuest.runtimes = false;
    virtualisation.memorySize = 1024;
    # what the box would send, for the test to send
    environment.etc."commonty-test/spec.json".source = spec;
    # the box's end of the game channel, as qemu.rs gives a game server's
    # QEMU: a socket in QEMU's working directory, the test's state directory
    virtualisation.qemu.options = [
      "-chardev socket,id=game,path=game.sock,server=on,wait=off"
      "-device virtio-serial-pci,id=gameserial"
      "-device virtserialport,bus=gameserial.0,chardev=game,name=commonty.game.0"
    ];
  };
}
