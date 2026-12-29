# A real computer on a box: the controller's signed orders make it, start it
# (its own user, an encrypted disk on the NixOS image, a first-boot seed, a
# NIC on its owner's private network), and the owner's key reaches its SSH
# from her laptop, over that network, by its .internal name. From
# inside it: the internet answers; the box (10.0.2.2 and its own addresses),
# its home's LAN, port 25 and a mining port do not. Then save now, resize,
# rebuild keeping /home, Trash and back, a replayed or forged order, and a
# save taken out, the computer lost with all its box had of it, and made again.
{ inputs, self, os ? "nixos" }:
{ lib, pkgs, ... }:
let
  egress = import ./compute-egress.nix { inherit inputs self; } { inherit lib pkgs; };
  # the private network's test tool: a box's network service with its attach
  # socket, the records' sources, a relay, a member's device
  privnet = pkgs.callPackage ../../core/network/package.nix { testing = true; };
  # the test's controller, public: its seed is 32 bytes of 9
  controller = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  pins = {
    fleet = lib.strings.replicate 32 "06";
    controller_key = controller;
    controller_epoch = 1;
    box_id = 7;
  };
  # an order as the controller signs it (commonty-control-worker's wire
  # format): sign-order SEQUENCE [SEED] < order.json
  sign = pkgs.writers.writePython3Bin "sign-order" { libraries = [ pkgs.python3Packages.cryptography ]; doCheck = false; } ''
    import json
    import struct
    import sys
    import time
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    seed = bytes([int(sys.argv[2]) if len(sys.argv) > 2 else 9] * 32)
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
    env["signature"] = Ed25519PrivateKey.from_private_bytes(seed).sign(out).hex()
    print(json.dumps(env))
  '';
  # a save taken off the box piece by piece and put back, as the owner's app
  # does it (app/computers/src/saves.rs), kept in a folder:
  # save-tool out|back NODE FOLDER
  save = pkgs.writers.writePython3Bin "save-tool" { doCheck = false; } ''
    import base64
    import hashlib
    import json
    import os
    import socket
    import sys
    import time
    what, node, at = sys.argv[1:]
    piece = 4 << 20


    def ask(**save):
        s = socket.socket(socket.AF_UNIX)
        s.connect("/run/commonty-compute/now.sock")
        s.sendall(json.dumps(dict(node=node, save=save)).encode() + b"\n")
        v = json.loads(s.makefile().readline())
        assert "ok" in v, v
        return v["ok"]


    def pieces(disk, **more):
        n = 0
        while n is not None:
            v = ask(do="pieces", disk=disk, **{"from": n}, **more)
            yield from v["pieces"]
            n = v["next"]


    if what == "out":
        ask(do="begin", base=None)
        while True:
            st = ask(do="status")
            if not st["making"]:
                break
            time.sleep(1)
        assert st["error"] is None, st
        os.makedirs(at)
        disks = {}
        for disk, d in st["ready"]["disks"].items():
            disks[disk] = dict(bytes=d["bytes"], pieces=[p for p in pieces(disk) if p[1]])
            for n, h in disks[disk]["pieces"]:
                b = base64.b64decode(ask(do="read", disk=disk, piece=n)["bytes_b64"])
                assert hashlib.sha256(b).hexdigest() == h
                open(f"{at}/{h}", "wb").write(b)
        json.dump(dict(os=st["os"], frozen=st["ready"]["frozen"], disks=disks), open(f"{at}/list", "w"))
        ask(do="taken", save=st["ready"]["save"])
    else:
        s = json.load(open(f"{at}/list"))
        assert s["frozen"]
        size = sum(len(d["pieces"]) for d in s["disks"].values()) * piece
        restore = ask(do="put-begin", root=s["disks"]["root"]["bytes"], home=s["disks"]["home"]["bytes"], os=s["os"], bytes=size)["putting"]
        for disk, d in s["disks"].items():
            for n, h in d["pieces"]:
                ask(do="put", restore=restore, disk=disk, piece=n, bytes_b64=base64.b64encode(open(f"{at}/{h}", "rb").read()).decode())
            assert [p for p in pieces(disk, restored=True) if p[1]] == d["pieces"]
        ask(do="put-end", restore=restore)
        # said again to an app that did not hear it
        ask(do="put-end", restore=restore)
  '';
in
egress
// {
  passthru.scriptEnv = { inherit os; };
  # the box is a container on the test's host, so the computer runs on the
  # host's KVM beside it (tests/lib/box-container.nix)
  containers.box = lib.mkMerge [
    egress.nodes.box
    {
      imports = [ ../lib/box-container.nix ];
      commonty.compute = {
        inherit pins;
        attach = "/run/privnet.sock";
        # what a box builds itself (os/services/compute/images.nix)
        images = "${pkgs.callPackage ../../core/compute/images { inherit inputs os; }}";
        capacity = { cpuMillis = 2000; memory = 1610612736; };
      };
      environment.systemPackages = [ sign save pkgs.openssh pkgs.qemu_kvm pkgs.socat privnet ];
    }
  ];
  nodes = removeAttrs egress.nodes [ "box" ] // {
    # the relay, and the owner's laptop on her network
    internet = lib.mkMerge [
      egress.nodes.internet
      { environment.systemPackages = [ privnet pkgs.openssh pkgs.dnsutils ]; }
    ];
  };
}
