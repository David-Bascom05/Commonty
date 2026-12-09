# A real Windows job through the installed executor: the host's Windows
# machine (UEFI with Secure Boot, a TPM, AHCI, the request on a raw disk),
# the guest's executor as SYSTEM and the engine as the plain `runner`
# account. The image is one build.sh made from Microsoft's evaluation media
# (never used for jobs), added to the store by hand: it cannot be built in
# a sandbox (Setup needs minutes of a VM and the image is the box's own).
#   build: KEY=dummy:<Microsoft's generic key> OUT=<dir> core/ci/images/windows (evaluation)
#   add:   nix-store --add-fixed sha256 <dir>/commonty-ci-windows-evaluation.qcow2
#   pin:   its SHA-256 in windows-image.json
{ inputs, self }:
{ pkgs, lib, ... }:
let
  executor = pkgs.callPackage ../../core/ci/package.nix { };
  fixture = pkgs.callPackage ../../core/ci/package.nix { testing = true; };
  pin = lib.importJSON ./windows-image.json;
  image = pkgs.requireFile {
    name = "commonty-ci-windows-evaluation.qcow2";
    inherit (pin) sha256;
    message = "Build the evaluation Windows image and add it to the store (tests/ci/ci-vm-windows.nix).";
  };
  windows = (pkgs.callPackage ../../core/ci/images/windows { }).firmware;
  pins = {
    controller = "6e7a1cdd29b0b78fd13af4c5598feff4ef2a97166e3ca6f2e4fbfccd80505bf1";
    controller_epoch = 1;
    fleet = "0606060606060606060606060606060606060606060606060606060606060606";
    target = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  };
  owner = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";
in {
  nodes.box = { config, ... }: {
    imports = [ ../../os/services/ci ];
    virtualisation.memorySize = 5120;
    virtualisation.cores = 4;
    virtualisation.diskSize = 65536;
    virtualisation.qemu.options = [ "-cpu host" ];
    boot.kernelModules = [ "kvm-intel" "kvm-amd" ];
    environment.systemPackages = [ executor fixture pkgs.git pkgs.python3 pkgs.jq pkgs.socat pkgs.qemu_kvm ];
    commonty.ci = {
      enable = true;
      settings = { target_key = pins.target; start_pins = pins; };
      installed = {
        images = { };
        host_os = "Linux"; host_architecture = "X86_64"; apple_hardware = false;
        maximum_cpu_millis = 2000; maximum_memory_bytes = 3758096384;
        maximum_scratch_bytes = 343597383680;
        inherit windows;
      };
    };
    systemd.services.commonty-ci-transport.preStart = lib.mkBefore ''
      ${pkgs.python3}/bin/python3 - <<'PY'
      import json, os, time
      path = '/etc/commonty-ci/config.json'
      config = json.load(open(path))
      config['installed']['images']['${pin.sha256}'] = dict(path='${image}', os='Windows', architecture='X86_64',
          firmware=None, virtual_size=${toString pin.virtual_size}, name='windows', previous=False)
      os.unlink(path)
      with open(path, 'w') as out: json.dump(config, out)
      os.chmod(path, 0o644)
      os.makedirs('/var/lib/commonty-ci-private', exist_ok=True)
      with open('/var/lib/commonty-ci-private/owner-key', 'w') as out:
          json.dump(dict(key='${owner}', version=1, box_epoch=2, at=int(time.time())), out)
      PY
    '';
  };
  passthru.scriptEnv = { imageHash = pin.sha256; inherit windows; qemu = "${pkgs.qemu_kvm}/bin/qemu-system-x86_64"; };
}
