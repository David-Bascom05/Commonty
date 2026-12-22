# A game server on Cloud Hypervisor, end to end: the controller's orders make
# and start it from a games image (here without its runtimes: the runner and
# its channel), and the box reaches its runner over the game channel, the
# VM's own vsock port 1025, as its user; the box's watch asks it too. Its
# disks are on its ZFS dataset, as a computer's (compute-boot).
{ inputs, self }:
{ lib, pkgs, ... }:
let
  controller = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  pins = {
    fleet = lib.strings.replicate 32 "06";
    controller_key = controller;
    controller_epoch = 1;
    box_id = 7;
  };
  # an order as the controller signs it: sign-order SEQUENCE < order.json
  sign = pkgs.writers.writePython3Bin "sign-order" { libraries = [ pkgs.python3Packages.cryptography ]; doCheck = false; } ''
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
  images = pkgs.callPackage ../../core/compute/images { os = "games"; runtimes = false; };
in
{
  containers.box = { config, ... }: {
    imports = [ ../../os/services/compute ../lib/box-container.nix ];
    commonty.compute = {
      enable = true;
      inherit pins;
      images = "${images}";
      capacity = { cpuMillis = 2000; memory = 1610612736; };
    };
    networking.firewall.enable = false;
    environment.systemPackages = [ sign config.boot.zfs.package pkgs.openssh ];
    # the computers' state on ZFS, as on a box: a sparse file the host's
    # ZFS module opens (tests/ci/zfs-spool.nix)
    boot.supportedFilesystems = [ "zfs" ];
    boot.zfs.forceImportRoot = false;
    networking.hostId = "c0c0c0c1";
    systemd.services.compute-state-pool = {
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-compute.service" ];
      requiredBy = [ "commonty-compute.service" ];
      path = [ config.boot.zfs.package pkgs.coreutils ];
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        truncate -s 32G /var/lib/commonty-test-zfs/games0
        zpool create -f -O mountpoint=none -O compression=off tank /var/lib/commonty-test-zfs/games0
        zfs create -o mountpoint=/var/lib/commonty-compute tank/compute
      '';
    };
  };
}
