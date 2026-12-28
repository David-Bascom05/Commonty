# A site from a push to being taken down (docs/design/sites.md, Tests): the
# member's laptop and two boxes of theirs in one home, with the storage and
# users services of tests/storage/storage.nix. Sites are switched on here only;
# no domain, tunnel or service outside is reached.
{
  inputs,
  self,
  # the boxes start on the release before, which knows no sites (back.nix)
  older ? false,
  # only the fleet's owner, Ann, has sites, under the domain the boxes' Git is
  # under too (owner.nix)
  ownerOnly ? false,
}:
{ pkgs, lib, ... }:
let
  boxes = [
    "a1"
    "a2"
  ];
  fixture = lib.importJSON ../../workers/storage/fixture.json;
  keys = import "${inputs.nixpkgs}/nixos/tests/ssh-keys.nix" pkgs;
  git = self.packages.${pkgs.stdenv.hostPlatform.system}.git-testing;
in
{
  imports = [
    (import ../storage/storage.nix {
      inherit inputs self;
      only = boxes;
      older = lib.optionals older boxes;
      # a front door passes Git on to the other box, whose address it has from
      # the signed boxes list
      flat = ownerOnly;
      listEvery = if ownerOnly then 60 else null;
    })
  ];
  nodes =
    lib.genAttrs (boxes ++ lib.optionals older (map (n: "${n}next") boxes)) (
      n:
      { config, nodes, ... }:
      let
        new = !older || lib.hasSuffix "next" n;
      in
      {
        imports = lib.optionals new [
          ../../os/services/sites
          {
            commonty.sites = {
              enable = true;
              domain = "sites.example";
            };
          }
        ]
        ++ lib.optionals ownerOnly [
          ../../os/services/git
          inputs.sops-nix.nixosModules.sops
          {
            commonty.sites = {
              inherit ownerOnly;
              # a1 and a2, as storage.nix has them
              boxes = [
                "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737"
                "204040e364c10f2bec9c1fe500a1cd4c247c89d650a01ed7e82caba867877c21"
              ];
            };
            commonty.git = {
              enable = true;
              package = self.packages.${pkgs.stdenv.hostPlatform.system}.git-box;
              site = null;
              tunnel = false;
              namesFile = "${pkgs.writeText "names" "ann ${fixture.owner}\n"}";
              every = 2;
              stateDir = "/var/lib/git-served";
              movedFrom = null;
            };
            networking.hosts."127.0.0.1" = [ "git.sites.example" ];
            environment.systemPackages = [ pkgs.git ];
          }
        ];
        # what os/base/options.nix gives a box from the fleet's file
        options.commonty.fleet = lib.mkOption { type = lib.types.attrs; };
        config = {
          # what is left once the box has kept its own part of them (copies.rs)
          virtualisation.cores = 2;
          virtualisation.memorySize = lib.mkForce 3072;
          commonty.fleet = {
            inherit (config.commonty.storage) usersOwner adminKeys;
            usersUrl = "http://127.0.0.1:8788";
            usersNamesKey = nodes.cloud.systemd.services.storage-worker.environment.NAMES_KEY;
          };
          commonty.storage.adminKeys = [ keys.snakeOilEd25519PublicKey ];
          # the member's own boxes: no allowance is asked for
          commonty.storage.ownersFile = "${pkgs.writeText "owners" fixture.owner}";
          # asks the box's store one thing over its socket (retention_rpc.rs)
          environment.systemPackages = [
            (pkgs.writers.writePython3Bin "ask-store" { flakeIgnore = [ "E501" ]; } ''
              import json
              import socket
              import struct
              import sys

              s = socket.socket(socket.AF_UNIX)
              s.connect("/run/commonty-retention/store.sock")
              ask = json.dumps({"disk": 0, "op": sys.argv[1], "name": sys.argv[2]}).encode()
              s.sendall(struct.pack("<Q", len(ask)) + ask + struct.pack("<Q", 0))
              s.shutdown(socket.SHUT_WR)
              print(s.makefile("rb").read().decode(errors="replace"))
            '')
            # so many connections to a port here, held and never used; from
            # several addresses, as one has fewer ports than that
            (pkgs.writers.writePython3Bin "hold-open" { flakeIgnore = [ "E501" ]; } ''
              import errno
              import socket
              import sys
              import time

              held = []
              for i in range(int(sys.argv[1])):
                  s = socket.socket()
                  s.setblocking(False)
                  s.bind((f"127.0.1.{1 + i % 8}", 0))
                  if s.connect_ex(("127.0.0.1", int(sys.argv[2]))) not in (0, errno.EINPROGRESS):
                      sys.exit("not connected")
                  held.append(s)
              print("held", flush=True)
              time.sleep(600)
            '')
          ];
          # looks up one name, as a home's router does
          services.dnsmasq = {
            enable = true;
            settings.address = "/users.test/127.0.0.1";
          };
          networking.nameservers = [ "127.0.0.1" ];
          # the users service is taken over https or from this machine only
          systemd.services.users-here = {
            wantedBy = [ "multi-user.target" ];
            before = [ "commonty-sites.service" ];
            serviceConfig.ExecStart = "${lib.getExe pkgs.socat} TCP-LISTEN:8788,bind=127.0.0.1,fork,reuseaddr TCP:10.1.0.100:8788";
          };
        };
      }
    )
    // {
      # the admin's order to suspend a site goes out from here too
      laptop.environment.etc."admin-key" = {
        source = keys.snakeOilEd25519PrivateKey;
        mode = "0400";
      };
      laptop.environment.etc."fleet.json".text = builtins.toJSON { adminKeys = [ keys.snakeOilEd25519PublicKey ]; };
      laptop.environment.variables = lib.mkIf ownerOnly { COMMONTY_TEST_OWNER_ONLY = "1"; };
      laptop.environment.systemPackages = [
        git
        pkgs.git
        (pkgs.python3.withPackages (p: [ p.pyyaml ]))
      ];
    };
}
