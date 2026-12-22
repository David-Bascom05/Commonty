# Computers beside the real storage service, as on a box: the storage box
# service (os/services/storage) runs the private networks' router and hands
# its attach socket to the compute service's group (#237 shipped a box where
# it could not), and the compute service (os/services/compute) starts two
# computers on their owner's network through it. One reaches the other's
# SSH by its .internal name; then one is purged and its disks and user are
# freed; what a computer is doing now is asked as the network service asks.
# The records come from the private network's test tool (`privnet
# issue`, the users log, chains and the controller's placements under its
# test keys), told to the storage service's feed socket as the control
# agent tells it placements.
{ inputs, self, engine ? "cloud-hypervisor" }:
{ lib, pkgs, ... }:
let
  privnet = pkgs.callPackage ../../core/network/package.nix { testing = true; };
  # the test tool's signers (core/network/testing: FLEET, NAMES, CONTROLLER
  # and the admin's key)
  usersOwner = "00e3c56b91ab0a017174b96645eaf928366cdbae1e87fd21bf86661d86f3e7ef";
  namesKey = "8e486e8fb79499dba2a789c6b1639d409495233c79e0eaf52e2ea1fc9dbbb73f";
  networkController = "62a611b472d89b0e5fc93c069b9f700b4c552d55bc0e87b56008ef17b6b2bebe";
  admin = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBl/ayPhbIUyxqvIOPrNXqeJvgx2spIDNAOb+os9No1h";
  pins = {
    fleet = lib.strings.replicate 32 "06";
    # the orders' controller: its seed is 32 bytes of 9
    controller_key = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
    controller_epoch = 1;
    box_id = 7;
  };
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
  # a command run in a computer through its guest agent, as the computer's
  # user reaches it: guest-exec UID ID STDIN-FILE ARGV...; its output out,
  # its exit code as this one's
  guest = pkgs.writers.writePython3Bin "guest-exec" { doCheck = false; } ''
    import base64
    import json
    import os
    import random
    import socket
    import sys
    import time
    uid, cid, stdin = int(sys.argv[1]), sys.argv[2], sys.argv[3]
    # read as root, before becoming the computer's user
    data = None if stdin == "-" else open(stdin, "rb").read()
    os.setgroups([])
    os.setgid(uid)
    os.setuid(uid)
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(60)
    vm = f"/run/commonty-compute/{cid}/vm"
    if os.path.exists(f"{vm}/vsock.sock"):
        # Cloud Hypervisor: the agent is the guest's vsock port 1024
        s.connect(f"{vm}/vsock.sock")
        s.sendall(b"CONNECT 1024\n")
        line = b""
        while not line.endswith(b"\n"):
            b = s.recv(1)
            if not b:
                sys.exit("nothing listens on the guest's agent port yet")
            line += b
        assert line.startswith(b"OK "), line
    else:
        s.connect(f"{vm}/agent.sock")
    f = s.makefile("rw")


    def ask(cmd, **args):
        f.write(json.dumps(dict(execute=cmd, arguments=args)) + "\n")
        f.flush()
        while True:
            a = json.loads(f.readline())
            if "error" in a:
                sys.exit(f"{cmd}: {a['error']}")
            if "return" in a:
                return a["return"]


    # answers queue across connections: past them all first
    n = random.randrange(1 << 30)
    f.write(json.dumps(dict(execute="guest-sync", arguments=dict(id=n))) + "\n")
    f.flush()
    while json.loads(f.readline()).get("return") != n:
        pass
    args = dict(path=sys.argv[4], arg=sys.argv[5:], **{"capture-output": True})
    if data is not None:
        args["input-data"] = base64.b64encode(data).decode()
    pid = ask("guest-exec", **args)["pid"]
    while True:
        st = ask("guest-exec-status", pid=pid)
        if st["exited"]:
            break
        time.sleep(0.5)
    sys.stdout.write(base64.b64decode(st.get("out-data", "")).decode())
    sys.stderr.write(base64.b64decode(st.get("err-data", "")).decode())
    sys.exit(st.get("exitcode", 1))
  '';
in
{
  # on Cloud Hypervisor (the computers' state on ZFS, as on a box) and on
  # QEMU (compute-storage-qemu); the box is a container on the test's host,
  # so its computers run on the host's KVM beside it (tests/lib/box-container.nix)
  name = lib.mkForce (if engine == "qemu" then "compute-storage-qemu" else "compute-storage");
  passthru.scriptEnv = { inherit engine; };
  containers.box =
    { config, ... }:
    {
      imports = [
        ../../os/services/storage
        ../../os/services/compute
        ../lib/box-container.nix
      ];
      commonty.compute.engines.linux = engine;
      boot.supportedFilesystems = lib.optional (engine != "qemu") "zfs";
      boot.zfs.forceImportRoot = false;
      networking.hostId = "c0c0c0c0";
      # the pool a sparse file the host's ZFS module opens (tests/ci/zfs-spool.nix)
      systemd.services.compute-state-pool = lib.mkIf (engine != "qemu") {
        wantedBy = [ "multi-user.target" ];
        before = [ "commonty-compute.service" ];
        requiredBy = [ "commonty-compute.service" ];
        path = [ config.boot.zfs.package pkgs.coreutils ];
        serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
        script = ''
          truncate -s 32G /var/lib/commonty-test-zfs/compute0
          zpool create -f -O mountpoint=none -O compression=off tank /var/lib/commonty-test-zfs/compute0
          zfs create -o mountpoint=/var/lib/commonty-compute tank/compute
        '';
      };
      networking.firewall.enable = false;
      commonty.storage = {
        enable = true;
        package = self.packages.${pkgs.stdenv.hostPlatform.system}.storage;
        region = "r";
        home = "h";
        name = "box";
        worker = null;
        # no users service answers here: the records come over the feed
        usersUrl = "http://127.0.0.1:9";
        inherit usersOwner;
        adminKeys = [ admin ];
        usersNamesKey = namesKey;
        controlKey = networkController;
        keyFile = "/var/lib/storage-key/box.key";
      };
      # its node key is the test tool's box "2", where the records place
      # craft.alice and replica.blog.alice
      systemd.services.commonty-storage.serviceConfig.ExecStartPre = lib.mkBefore [
        "+${pkgs.writeShellScript "box-key" ''
          ${pkgs.coreutils}/bin/install -d -o commonty-storage -m 700 /var/lib/storage-key
          printf '${lib.concatStrings (lib.replicate 32 "\\x02")}' > /var/lib/storage-key/box.key
          ${pkgs.coreutils}/bin/chown commonty-storage /var/lib/storage-key/box.key
          ${pkgs.coreutils}/bin/chmod 600 /var/lib/storage-key/box.key
        ''}"
      ];
      commonty.compute = {
        enable = true;
        inherit pins;
        images = "${pkgs.callPackage ../../core/compute/images { }}";
        # two 1 GiB computers and their QEMUs
        capacity = { cpuMillis = 2000; memory = 2818572288; };
      };
      environment.systemPackages = [ sign guest privnet pkgs.openssh pkgs.jq ];
    };
}
