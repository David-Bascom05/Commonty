# A game server rebuilt on a real box: made from box release 0.48's games
# image, with a world, settings, a mod and two backups, then given this
# release's. All of it is there after, under the same user number, and the
# game runs. Then again with the service and the VM killed before each
# program the rebuild runs and after the last one, and with the box's disk
# too small for the image, and full as the new system disk is made: each
# time a server that starts, the old or the new, with all of it there.
#
# Killed, not unplugged: what the box had written but not yet on the disk
# is not lost here (core/compute/box/src/host.rs syncs it).
{ inputs, self }:
{ lib, pkgs, ... }:
let
  # for good: the server of an image that is out there
  v048 = builtins.fetchTree {
    type = "github";
    owner = "David-Bascom05";
    repo = "Commonty";
    rev = "499a8ddc4fa2fa7e31505c3e05991dc36f2093c1"; # v0.48
    narHash = "sha256-BD1IX+Cw4F77/y8LVlswN2BBt2lCGZU5Tjk5XQQ7cns=";
  };
  # core/compute/images, without the runtimes a stand-in game has no use for
  image =
    tree:
    import (pkgs.path + "/nixos/lib/make-disk-image.nix") {
      inherit pkgs lib;
      name = "commonty-compute-games";
      config =
        (import (pkgs.path + "/nixos") {
          system = pkgs.stdenv.hostPlatform.system;
          configuration = {
            imports = [
              "${tree}/core/compute/images/games.nix"
              "${tree}/os/base/system/kernel.nix"
            ];
            commonty.gameGuest.runtimes = false;
            _module.args = { inherit inputs; };
          };
        }).config;
      format = "qcow2";
      partitionTableType = "legacy";
      diskSize = "auto";
      additionalSpace = "512M";
    };
  minecraft = lib.findFirst (
    g: g.id == "minecraft"
  ) null (lib.importJSON "${v048}/core/games/core/src/catalogue.json").games;
  # an install again would make another world; `sums` tells the bytes of what
  # must stay, how many files are not the game user's, that user, and each
  # backup's bytes
  game = minecraft // {
    id = "stand-in";
    settings = [
      {
        var = "MOTD";
        label = "Message";
        help = "";
        default = "hello";
        editable = true;
        required = false;
        kind = "text";
      }
    ];
    mods = {
      source = "modrinth";
      folder = "mods";
      loader = "fabric";
    };
    recipe = {
      install = "mkdir -p world && head -c 300000 /dev/urandom | base64 > world/level.dat";
      startup = lib.concatStringsSep "; " [
        "sum() { find \"$@\" -type f | sort | xargs sha256sum | sha256sum | cut -c1-32; }"
        "backups() { for d in /home/commonty-game/saves/0*; do echo \"$(basename $d)=$(cd $d && sum .)\"; done | paste -sd,; }"
        "echo '== up'"
        (
          "while read l; do case \"$l\" in "
          + lib.concatStrings [
            "save) echo saved;; "
            "list) echo 'There are 0 of a max of 5 players online:';; "
            "sums) echo \"sums $(sum world mods server.properties) $(find /home/container /home/commonty-game ! -uid $(id -u) | wc -l) $(id -u):$(id -g) $(backups)\";; "
            "grow) echo more >> world/level.dat; echo grown;; "
            "stop) exit 0;; "
          ]
          + "esac; done"
        )
      ];
      ready = "== up";
      stop = "stop";
      files."server.properties" = {
        parser = "properties";
        find.motd = "{{server.build.env.MOTD}}";
      };
    };
    rcon = null;
    whitelist = null;
    world = [ "world" ];
    commands = {
      save = "save";
      saved = "saved";
      list = "list";
    };
  };
  # the test's controller, public: its seed is 32 bytes of 9
  controller = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  pins = {
    fleet = lib.strings.replicate 32 "06";
    controller_key = controller;
    controller_epoch = 1;
    box_id = 7;
  };
  sign =
    pkgs.writers.writePython3Bin "sign-order"
      {
        libraries = [ pkgs.python3Packages.cryptography ];
        doCheck = false;
      }
      ''
        import json
        import struct
        import sys
        import time
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        env = dict(fleet="${pins.fleet}", audience="compute/box/${toString pins.box_id}",
                   sender=0, epoch=${toString pins.controller_epoch}, sequence=int(sys.argv[1]),
                   expires=int(time.time()) + 100, operation="compute-v1",
                   payload=json.dumps(json.load(sys.stdin)))
        out = b"commonty-control/v1\0"
        for k in ("fleet", "audience", "operation", "payload"):
            b = env[k].encode()
            out += struct.pack(">I", len(b)) + b
        for k in ("sender", "epoch", "sequence", "expires"):
            out += struct.pack(">Q", env[k])
        env["signature"] = Ed25519PrivateKey.from_private_bytes(bytes([9] * 32)).sign(out).hex()
        print(json.dumps(env))
      '';
  # the private network's end of the server's NIC: a place on it, and a link
  # nobody is at the other end of
  attach = pkgs.writers.writePython3 "attach" { doCheck = false; } ''
    import json
    import os
    import socket
    s = socket.socket(socket.AF_UNIX)
    s.bind("/run/attach.sock")
    s.listen()
    kept = []
    place = dict(mac="02:5e:00:11:22:33", v4="100.70.1.2/16", v6="fd12:3456:789a::1:2/48",
                 dns=["fd12:3456:789a::53"], domain="internal", mtu=1280)
    while True:
        c, _ = s.accept()
        c.recv(4096)
        ours, theirs = socket.socketpair()
        kept.append(ours)
        socket.send_fds(c, [json.dumps(place).encode() + b"\n"], [theirs.fileno()])
        theirs.close()
        c.close()
  '';
  # systemctl and systemd-run as the box calls them, every program of a
  # rebuild but the ones on its own files among them. Armed (/run/cut/on),
  # each call but `is-active` is counted; the one numbered in /run/cut/before
  # or /run/cut/after takes the power: the service and the VM are gone at once.
  # With /run/cut/fill the disk is full while a system disk is made
  cut =
    name:
    pkgs.writeShellScript name ''
      PATH=/run/current-system/sw/bin
      real=${pkgs.systemd}/bin/${name}
      if [ ! -e /run/cut/on ] || [ "$1" = is-active ]; then exec $real "$@"; fi
      n=$(($(cat /run/cut/calls 2>/dev/null || echo 0) + 1))
      echo $n > /run/cut/calls
      echo "$n ${name} $*" >> /run/cut/log
      gone() {
        rm -f /run/cut/on
        # the VM first: the service, back at once, must not find it running
        ${pkgs.systemd}/bin/systemctl kill -s KILL 'commonty-computer-*'
        while ${pkgs.systemd}/bin/systemctl is-active --quiet 'commonty-computer-*'; do sleep 0.1; done
        kill -9 $PPID
        touch /run/cut/done
        exit 1
      }
      if [ "$n" = "$(cat /run/cut/before 2>/dev/null)" ]; then gone; fi
      case "$*" in *" create "*" -b "*)
        if [ -e /run/cut/fill ]; then
          zfs set refreservation=$(($(zfs get -Hp -o value available tank/data) - 262144)) tank/hold
          sync
          $real "$@"; r=$?
          zfs set refreservation=none tank/hold
          exit $r
        fi;;
      esac
      if [ "$n" = "$(cat /run/cut/after 2>/dev/null)" ]; then
        # not the box's to wait for: it is gone as the program answers
        $real "$@"
        gone
      fi
      exec $real "$@"
    '';
in
{
  containers.box = { config, ... }: {
    imports = [
      ../../os/services/compute
      ../lib/box-container.nix
    ];
    commonty.compute = {
      enable = true;
      inherit pins;
      attach = "/run/attach.sock";
      images = "/var/lib/images";
      capacity = {
        cpuMillis = 2000;
        memory = 1610612736;
      };
    };
    environment.systemPackages = [
      sign
      pkgs.jq
      pkgs.openssh
      config.boot.zfs.package
    ];
    environment.etc."commonty-test/game.json".text = builtins.toJSON game;
    # another system for each rebuild: the same one under a second name is one
    environment.etc."commonty-test/images".text = "${image v048}/nixos.qcow2 ${image self}/nixos.qcow2";
    systemd.services.attach = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = attach;
    };
    # the box's disk, whose room the test takes away (tests/ci/zfs-spool.nix)
    boot.supportedFilesystems = [ "zfs" ];
    boot.zfs.forceImportRoot = false;
    networking.hostId = "c1c1c1c1";
    systemd.services.disk = {
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-compute.service" ];
      requiredBy = [ "commonty-compute.service" ];
      path = [
        config.boot.zfs.package
        pkgs.coreutils
        pkgs.jq
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        truncate -s 24G /var/lib/commonty-test-zfs/compute0
        zpool create -f -O mountpoint=none -O compression=off tank /var/lib/commonty-test-zfs/compute0
        zfs create -o mountpoint=/var/lib/commonty-compute tank/data
        zfs create tank/hold
        mkdir -p /var/lib/images /run/cut
        read -r old new < /etc/commonty-test/images
        ln -s "$old" /var/lib/images/games.qcow2
        jq '.systemctl = "${cut "systemctl"}" | .systemd_run = "${cut "systemd-run"}"' /etc/commonty-compute/config.json > /run/cut/config.json
      '';
    };
    systemd.services.commonty-compute.serviceConfig.ExecStart =
      lib.mkForce "${lib.getExe config.commonty.compute.package} serve /run/cut/config.json";
  };
}
