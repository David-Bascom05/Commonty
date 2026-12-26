# A real computer on a box: the controller's signed orders make it, start it
# (its own user, an encrypted disk on the NixOS image, a first-boot seed, a
# NIC on its owner's private network), and the owner's key reaches its SSH
# from her laptop, over that network, by its .internal name. From
# inside it: the internet answers; the box (10.0.2.2 and its own addresses),
# its home's LAN, port 25 and a mining port do not. Then save now, resize,
# rebuild keeping /home, Trash and back, and a replayed or forged order.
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
      environment.systemPackages = [ sign pkgs.openssh pkgs.qemu_kvm pkgs.socat privnet ];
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
