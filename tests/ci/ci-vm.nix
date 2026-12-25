# The installed host adapter launches a real KVM guest with an encrypted
# overlay. The owner fixture supplies real signatures and encrypted Git content.
# The box is a container on the test's host (tests/lib/box-container.nix), so
# the job's VM runs on the host's KVM beside it, not nested inside it.
{
  inputs,
  self,
  # the runner image the job runs in, and its disk size in MiB
  imageConfig ? ../../core/ci/guest.nix,
  diskSize ? 8192,
  # more shell lines for the job's step: what the image must give the job
  jobCheck ? "",
  # an image built otherwise (a derivation holding one qcow2), and the job's
  # memory and scratch it needs
  prebuilt ? null,
  memoryMiB ? 1536,
  scratchGiB ? 32,
  # seconds the job may take to reach its result
  candidateTimeout ? 360,
  # the engine the box runs Linux jobs on (docs/design/ci.md, VM engines)
  engine ? "cloud-hypervisor",
  # the job's network: "None", or "Outbound" (the egress test's)
  network ? "None",
}:
{ pkgs, lib, ... }:
let
  executor = pkgs.callPackage ../../core/ci/package.nix { };
  fixture = pkgs.callPackage ../../core/ci/package.nix { testing = true; };
  image = if prebuilt != null then prebuilt
    else pkgs.callPackage ../../core/ci/image.nix { inherit inputs; configuration = imageConfig; inherit diskSize; };
  catalog = pkgs.runCommand "ci-test-image-catalog" { } ''
    mkdir $out
    find ${image} -name '*.qcow2' -print > $out/path
    test "$(wc -l < $out/path)" = 1
    sha256sum "$(cat $out/path)" | cut -d' ' -f1 > $out/hash
  '';
  pins = {
    controller = "6e7a1cdd29b0b78fd13af4c5598feff4ef2a97166e3ca6f2e4fbfccd80505bf1";
    controller_epoch = 1;
    fleet = "0606060606060606060606060606060606060606060606060606060606060606";
    target = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  };
  # the box's owner (the fixture's key 4): the control agent writes this once
  # the box has joined; private jobs need a permit signed with it
  owner = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";
in {
  containers.box = { config, ... }: {
    imports = [ ../../os/services/ci ./zfs-spool.nix ../lib/box-container.nix ];
    environment.systemPackages = [ executor fixture pkgs.git pkgs.python3 pkgs.jq pkgs.curl ];
    commonty.ci = {
      enable = true;
      engines.linux = engine;
      settings = { target_key = pins.target; start_pins = pins; };
      installed = {
        images = { }; # populated by the fixture with the actual built image hash
        host_os = "Linux"; host_architecture = "X86_64"; apple_hardware = false;
        maximum_cpu_millis = 1000; maximum_memory_bytes = memoryMiB * 1048576;
        maximum_scratch_bytes = scratchGiB * 1073741824;
      };
    };
    # Keep the installed configuration format; only the test's image catalog is
    # filled at boot, after the derivation-produced hash is available.
    systemd.services.commonty-ci-transport.preStart = lib.mkBefore ''
      ${pkgs.python3}/bin/python3 - <<'PY'
      import json, subprocess
      path = '/etc/commonty-ci/config.json'
      config = json.load(open(path))
      image = open('${catalog}/path').read().strip()
      digest = open('${catalog}/hash').read().strip()
      config['installed']['images'][digest] = dict(path=image, os='Linux', architecture='X86_64', firmware=None, virtual_size=json.loads(subprocess.check_output(['${pkgs.qemu_kvm}/bin/qemu-img', 'info', '-U', '--output=json', image]))['virtual-size'], name='nixos', previous=False, engines=['qemu', 'cloud-hypervisor'])
      # /etc points into the immutable store. Replace only the test symlink.
      import os
      os.unlink(path)
      with open(path, 'w') as out: json.dump(config, out)
      # the unit preStart runs under UMask 0077: the attempt unit (the CI
      # user) reads this config, as it reads the store's copy on a real box
      os.chmod(path, 0o644)
      os.makedirs('/var/lib/commonty-ci-private', exist_ok=True)
      with open('/var/lib/commonty-ci-private/owner-key', 'w') as out: json.dump(dict(key='${owner}', version=1, box_epoch=2, at=int(__import__('time').time())), out)
      PY
    '';
  };
  passthru.scriptEnv = { imageHashFile = "${catalog}/hash"; inherit jobCheck; memoryMiB = toString memoryMiB; scratchGiB = toString scratchGiB; candidateTimeout = toString candidateTimeout; inherit engine network; };
}
