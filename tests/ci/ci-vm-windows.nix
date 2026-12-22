# A real Windows job through the installed executor: the host's Windows
# machine (UEFI with Secure Boot, a TPM, AHCI, the request on a raw disk),
# the guest's executor as SYSTEM and the engine as the plain `runner`
# account. The image is built here, with KVM, by the box's own builder
# (build.sh) from Microsoft's evaluation media (never used for jobs) and
# Microsoft's published generic key for the edition, which provision.ps1
# must clear like a real one. The box is a container on the test's host
# (tests/lib/box-container.nix): Windows runs on the host's KVM beside it.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  executor = pkgs.callPackage ../../core/ci/package.nix { };
  fixture = pkgs.callPackage ../../core/ci/package.nix { testing = true; };
  builders = pkgs.callPackage ../../core/ci/images/windows { };
  image = pkgs.runCommand "commonty-ci-windows-evaluation" { requiredSystemFeatures = [ "kvm" ]; } ''
    # Windows 11 Enterprise's KMS client key, as Microsoft publishes it
    export KEY=dummy:NPPR9-FWDCX-D2C8J-H872K-2YT43 OUT=$out SECRET_DIR=$TMPDIR
    export CPUS=$NIX_BUILD_CORES MEMORY=4096 DISK=128G
    ${builders.evaluation}
    mv $out/disk.qcow2 $out/commonty-ci-windows-evaluation.qcow2
  '';
  catalog = pkgs.runCommand "ci-windows-image-catalog" { nativeBuildInputs = [ pkgs.qemu_kvm pkgs.jq ]; } ''
    mkdir $out
    sha256sum ${image}/commonty-ci-windows-evaluation.qcow2 | cut -d' ' -f1 > $out/hash
    qemu-img info -U --output=json ${image}/commonty-ci-windows-evaluation.qcow2 | jq '."virtual-size"' > $out/size
  '';
  windows = builders.firmware;
  pins = {
    controller = "6e7a1cdd29b0b78fd13af4c5598feff4ef2a97166e3ca6f2e4fbfccd80505bf1";
    controller_epoch = 1;
    fleet = "0606060606060606060606060606060606060606060606060606060606060606";
    target = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  };
  owner = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";
in {
  containers.box = { config, ... }: {
    imports = [ ../../os/services/ci ./zfs-spool.nix ../lib/box-container.nix ];
    environment.systemPackages = [ executor fixture pkgs.git pkgs.python3 pkgs.jq pkgs.socat pkgs.qemu_kvm ];
    commonty.ci = {
      enable = true;
      settings = { target_key = pins.target; start_pins = pins; };
      installed = {
        images = { };
        host_os = "Linux"; host_architecture = "X86_64"; apple_hardware = false;
        maximum_cpu_millis = 2000; maximum_memory_bytes = 3758096384;
        maximum_scratch_bytes = 34359738368;
        inherit windows;
      };
    };
    systemd.services.commonty-ci-transport.preStart = lib.mkBefore ''
      ${pkgs.python3}/bin/python3 - <<'PY'
      import json, os, time
      path = '/etc/commonty-ci/config.json'
      config = json.load(open(path))
      digest = open('${catalog}/hash').read().strip()
      config['installed']['images'][digest] = dict(path='${image}/commonty-ci-windows-evaluation.qcow2', os='Windows',
          architecture='X86_64', firmware=None, virtual_size=int(open('${catalog}/size').read()), name='windows', previous=False)
      os.unlink(path)
      with open(path, 'w') as out: json.dump(config, out)
      os.chmod(path, 0o644)
      os.makedirs('/var/lib/commonty-ci-private', exist_ok=True)
      with open('/var/lib/commonty-ci-private/owner-key', 'w') as out:
          json.dump(dict(key='${owner}', version=1, box_epoch=2, at=int(time.time())), out)
      PY
    '';
  };
  passthru.scriptEnv = { imageHashFile = "${catalog}/hash"; inherit windows; qemu = "${pkgs.qemu_kvm}/bin/qemu-system-x86_64"; };
}
