# A game server made by box release 0.48, rebuilt by this one (docs/design/
# games.md, Rebuild): the server is made on 0.48's own games image and holds a
# world, settings, a mod and two backups; its box then offers this tree's
# image. Rebuilt, all of it is there, its files are still the user's of the
# same number, and the game runs. On the way a disk with no room refuses it,
# and the power goes in the middle, on either side of the record. Then it moves
# (games.md, Moving a server): its world is taken out as its game stopped, and
# put on a server made anew, which plays only with the whole of it. The box is
# compute-storage's: the real compute and storage services, the server on its
# owner's network. The game is a stand-in, given as its owner's own; nothing is
# fetched from outside, and the runtimes (SteamCMD, Wine) are left out.
{ inputs, self }:
{ lib, pkgs, ... }:
let
  base = import ../compute/compute-storage.nix { inherit inputs self; } { inherit lib pkgs; };
  # the games image of a tree, as core/compute/images/default.nix makes it
  image =
    tree: name: more:
    import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
      inherit pkgs lib name;
      config =
        (import (pkgs.path + "/nixos") {
          system = pkgs.stdenv.hostPlatform.system;
          configuration = {
            imports = [
              (tree + "/core/compute/images/games.nix")
              (tree + "/os/base/system/kernel.nix")
            ]
            ++ more;
            commonty.gameGuest.runtimes = false;
            _module.args = { inherit inputs; };
          };
        }).config;
      format = "qcow2";
      partitionTableType = "legacy";
      diskSize = "auto";
      additionalSpace = "512M";
    };
  # the server's /home, made at its first start
  home.fileSystems."/home".options = lib.mkOverride 40 [
    "x-systemd.makefs"
    "x-systemd.device-timeout=30s"
  ];
  catalogue = builtins.fromJSON (builtins.readFile ../../core/games/core/src/catalogue.json);
  minecraft = builtins.head (builtins.filter (g: g.id == "minecraft") catalogue.games);
  game = minecraft // {
    id = "stand-in";
    # a source 0.48 knows
    mods = {
      source = "modrinth";
      loader = "fabric";
      folder = "mods";
    };
    settings = [
      {
        var = "MOTD";
        label = "Message";
        kind = "text";
        default = "none";
        editable = true;
        required = true;
        help = "";
      }
    ];
    recipe = {
      install = "mkdir -p world && echo made > world/level";
      startup = "echo '== up'; while read l; do case \"$l\" in save) echo saved;; stop) exit 0;; *) echo \"said $l\";; esac; done";
      ready = "== up";
      stop = "stop";
      files."server.properties" = {
        parser = "properties";
        find.motd = "{{server.build.env.MOTD}}";
      };
    };
    ports.SERVER_PORT = 25565;
    rcon = null;
    world = [ "world" ];
    commands = {
      save = "save";
      saved = "saved";
    };
  };
  settings = pkgs.writeText "settings.json" (
    builtins.toJSON {
      game.custom = game;
      settings.MOTD = "dana's own";
      auto_stop = false;
      backup_every_secs = 86400;
    }
  );
in
base
// {
  containers.box = lib.mkMerge [
    base.containers.box
    {
      # the offer, which the test moves from one image to the next
      commonty.compute.images = lib.mkForce "/var/lib/offered";
      # off when the test cuts the power, until the test puts it back
      systemd.services.commonty-compute.serviceConfig.Restart = lib.mkForce "no";
      # the guest's console, which QEMU keeps nowhere: read from its first line,
      # and in the log when a wait fails
      systemd.services.guest-console = {
        wantedBy = [ "multi-user.target" ];
        script = ''
          while :; do
            ${pkgs.socat}/bin/socat -u UNIX-CONNECT:/run/commonty-compute/0123456789abcdef/vm/console.sock STDOUT 2>/dev/null || true
            ${pkgs.coreutils}/bin/sleep 0.1
          done >> /var/log/guest-console
        '';
      };
      environment.etc = {
        "commonty-test/settings.json".source = settings;
        "commonty-test/released.qcow2".source = "${image "${inputs.games-made-by}" "games-0.48" [ home ]}/nixos.qcow2";
        "commonty-test/new.qcow2".source = "${image ../.. "games-new" [ ]}/nixos.qcow2";
      };
    }
  ];
}
