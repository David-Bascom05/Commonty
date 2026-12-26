# Mods in a game server's VM, driven as the box drives it, with stand-in games
# that load what they are told: one takes files, one fetches its mods itself by
# id. A file goes in as the game's own user, in the order the game's list has,
# and no archive, name or planted link takes one out of the game's folder; an
# id reaches the game's own files at its next start, beside what the person
# wrote there, and leaves them again. Nothing is fetched from outside.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  catalogue = builtins.fromJSON (builtins.readFile ../../core/games/core/src/catalogue.json);
  minecraft = builtins.head (builtins.filter (g: g.id == "minecraft") catalogue.games);
  game =
    {
      install,
      load,
      mods,
    }:
    minecraft
    // {
      inherit mods;
      recipe = {
        install = "mkdir -p world && echo hello > world/index.html; ${install}";
        startup = "${load}; echo '== up'; while read l; do case \"$l\" in stop) exit 0;; *) echo \"said $l\";; esac; done";
        ready = "== up";
        stop = "stop";
        files = { };
      };
      ports.SERVER_PORT = 8080;
      rcon = null;
      # no folders named: a backup is what the install did not put there
      world = [ ];
      commands = { };
    };
  spec =
    game:
    pkgs.writeText "spec.json" (
      builtins.toJSON {
        inherit game;
        env = {
          SERVER_PORT = "8080";
          MOD_IDS = "7";
        };
        memory_mib = 512;
        backup_every_secs = 3600;
      }
    );
  node = game: {
    imports = [ ../../core/games/guest.nix ];
    commonty.gameGuest.runtimes = false;
    virtualisation.memorySize = 1024;
    environment.etc."commonty-test/spec.json".source = spec game;
    virtualisation.qemu.options = [
      "-chardev socket,id=game,path=game.sock,server=on,wait=off"
      "-device virtio-serial-pci,id=gameserial"
      "-device virtserialport,bus=gameserial.0,chardev=game,name=commonty.game.0"
    ];
  };
in
{
  name = "games-mods-vm";
  nodes.files = node (game {
    install = "mkdir -p mods && echo own > mods/own.pak && echo own.pak > modlist.txt";
    load = "cp modlist.txt loaded.txt";
    mods = {
      source = "files";
      folder = "mods";
      kind = "files";
      ext = [ "pak" ];
      players = "same";
      list = {
        file = "modlist.txt";
        form = "files";
        ordered = true;
      };
    };
  });
  nodes.ids = node (game {
    install = "echo 111 > mods.txt";
    load = "cp mods.txt loaded.txt; echo \"$MOD_IDS\" > told.txt";
    mods = {
      source = "ids";
      players = "sent";
      ids = {
        site = "steam";
        ordered = true;
        tell = [
          {
            as = "lines";
            file = "mods.txt";
            line = "{id}";
            make = "";
          }
          {
            as = "var";
            var = "MOD_IDS";
            sep = ",";
          }
        ];
      };
    };
  });
}
