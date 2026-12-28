# CI's part of a box that goes from this release to the one before and forward
# again (back.nix has the part of sites): a private job of the owner's in each,
# sent, run and opened as in private-ci-vm, by that release's own programs and
# in its own image. What a box keeps for CI is the same all along: its keys,
# its spool on ZFS and the list of its images.
{ inputs, self }:
{
  pkgs,
  lib,
  config,
  ...
}:
let
  pins = {
    controller = "6e7a1cdd29b0b78fd13af4c5598feff4ef2a97166e3ca6f2e4fbfccd80505bf1";
    controller_epoch = 1;
    fleet = "0606060606060606060606060606060606060606060606060606060606060606";
    target = "fd1724385aa0c75b64fb78cd602fa1d991fdebf76b13c58ed702eac835e9f618";
  };
  # the box's owner (the fixture's key 4), as the control agent writes it
  owner = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";
  # a release's image, with its hash and the protocol its guest speaks
  imageOf =
    source:
    let
      image = pkgs.callPackage "${source}/core/ci/image.nix" {
        inherit inputs;
        configuration = "${source}/core/ci/guest.nix";
      };
    in
    pkgs.runCommand "ci-back-image" { nativeBuildInputs = [ pkgs.jq pkgs.qemu_kvm ]; } ''
      file=$(find ${image} -name '*.qcow2')
      size=$(qemu-img info -U --output=json "$file" | jq '."virtual-size"')
      jq -n --arg h "$(sha256sum "$file" | cut -d' ' -f1)" --arg p "$file" --argjson v "$size" \
        --slurpfile pin ${source}/core/ci/images/pin.json --slurpfile engines ${image}/engines.json '
        {($h): {name: "nixos", path: $p, os: "Linux", architecture: "X86_64", virtual_size: $v,
          source: {built: {revision: $pin[0].revision, attribute: "ci-image-nixos"}},
          guest_protocol: $pin[0].guest_protocol, previous: false, engines: $engines[0]}}' > $out
    '';
  images = {
    this = imageOf self;
    before = imageOf inputs.released;
  };
  # the list as it is once each release has built its image
  list = pkgs.runCommand "ci-back-images.json" { nativeBuildInputs = [ pkgs.jq ]; } ''
    jq -s 'add' ${images.this} ${images.before} > $out
  '';
  box =
    source:
    { config, ... }:
    {
      imports = [
        "${source}/os/services/ci"
        ./zfs-spool.nix
        ../lib/box-container.nix
      ];
      environment.systemPackages = [
        (pkgs.callPackage "${source}/core/ci/package.nix" { testing = true; })
        (pkgs.callPackage "${source}/core/control/package.nix" { })
        pkgs.git
        pkgs.jq
      ];
      # one name for the box in both its releases
      networking.hostName = lib.mkOverride 40 "box";
      # the test framework leaves switch-to-configuration out of a machine
      system.switch.enable = lib.mkForce true;
      # it makes the pool, once
      systemd.services.ci-spool-pool.restartIfChanged = false;
      commonty.ci = {
        enable = true;
        settings = {
          target_key = pins.target;
          start_pins = pins;
        };
        installed = {
          images = { };
          host_os = "Linux";
          host_architecture = "X86_64";
          apple_hardware = false;
          maximum_cpu_millis = 1000;
          maximum_memory_bytes = 1536 * 1048576;
          maximum_scratch_bytes = 32 * 1073741824;
        };
      };
    };
in
{
  name = "ci-back";
  containers.box = box self;
  # never started: the release before, which box becomes and leaves again
  containers.before = box inputs.released;
  passthru.scriptEnv = {
    inherit list owner;
    before = config.containers.before.system.build.toplevel;
    this = config.containers.box.system.build.toplevel;
    imageThis = images.this;
    imageBefore = images.before;
  };
}
