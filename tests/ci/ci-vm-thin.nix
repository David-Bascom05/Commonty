# A job's disk is a thin overlay on the shared image: only what the job
# writes counts against its scratch. A job on an image whose disk is 256 GiB
# runs on a box whose jobs may write 64 GiB at most, and a job writing more
# than its scratch is stopped (core/ci/executor/src/host.rs, Watch).
{ inputs, self, engine ? "cloud-hypervisor" }:
{ pkgs, lib, ... }:
let
  image = pkgs.callPackage ../../core/ci/image.nix { inherit inputs; };
  # the self-test image with a 256 GiB disk: GitHub's Windows runners' size
  big = pkgs.runCommand "ci-image-nixos-256g" { nativeBuildInputs = [ pkgs.qemu_kvm ]; } ''
    mkdir $out
    cp "$(find ${image} -name '*.qcow2' | head -1)" $out/nixos.qcow2
    chmod u+w $out/nixos.qcow2
    qemu-img resize -q $out/nixos.qcow2 256G
  '';
in
{
  imports = [
    (import ./ci-vm.nix {
      inherit inputs self;
      prebuilt = big;
      scratchGiB = 64;
      inherit engine;
    })
  ];
  name = lib.mkForce (if engine == "qemu" then "ci-vm-thin-qemu" else "ci-vm-thin");
  containers.box.environment.systemPackages = [ pkgs.qemu_kvm ];
}
