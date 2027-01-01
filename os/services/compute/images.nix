# The OS images a box offers remote computers (docs/design/compute.md). The
# box builds them itself, as CI's runner images are built (images.nix
# there): from the image revision pinned in the signed release
# (core/compute/images/pin.json), at idle priority under a CPU and memory
# cap, every six hours and after each boot, never failing the unit, and only
# if a quarter of the disk stays free. They are not in the OS release.
# Ready images are <os>.qcow2 in `dir`; the compute service copies one into
# its own state the first time a computer is made from it, so the one
# before can go once the next is in.
# A new game server only ever gets the pinned revision's image: one of before
# may not start with the runner this release expects, so at boot it is taken
# away (pinned.nix) and the box has no games image until the new one is built.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.compute;
  b = cfg.imageBuild;
  system = pkgs.stdenv.hostPlatform.system;
  say = import ../images/say.nix;
  pinned = import ./pinned.nix;
  # os: the flake check that builds it, and the disk it may take (GiB)
  known = {
    nixos = { attribute = "compute-image-nixos"; disk = 8; };
    # each distribution's own image, at most 0.6 GB, and as much again for its
    # base; built once the pinned revision has them (`images` below)
    ubuntu = { attribute = "compute-image-ubuntu"; disk = 4; };
    debian = { attribute = "compute-image-debian"; disk = 4; };
    fedora = { attribute = "compute-image-fedora"; disk = 4; };
    # the runtimes game servers reach for: SteamCMD, Wine, Java, .NET, Mono
    games = { attribute = "compute-image-games"; disk = 16; };
  };
  wanted = lib.concatMapStringsSep " " (n: "${n}:${known.${n}.attribute}:${toString known.${n}.disk}") b.images;
  script = pkgs.writeShellApplication {
    name = "commonty-compute-images";
    runtimeInputs = with pkgs; [ nix coreutils findutils jq ];
    excludeShellChecks = [ "SC2317" "SC2329" ];
    text = ''
      # never fails the unit: no image yet only means no computers placed here
      rev=${toString b.revision}
      dir=${b.dir}
      roots=$dir/roots
      mkdir -p "$roots"
      ${say "computers"}
      ${pinned}
      for entry in ${wanted}; do
        IFS=: read -r os attribute disk <<< "$entry"
        read -r size avail < <(df --output=size,avail -B1G /nix | tail -1)
        if (( (avail - disk) * 4 < size )); then
          echo "$os: not built, it would leave less than a quarter of the disk free"
          kept "$os" waiting "it would leave less than a quarter of the disk free"
          continue
        fi
        old=""
        [ -L "$roots/$os" ] && old=$(readlink "$roots/$os")
        if ! room ${toString b.memoryGiB}; then
          echo "$os: not built now, computers hold the memory"
          kept "$os" waiting "the computers running here hold the memory"
          continue
        fi
        say "$os" building
        # local store: the build runs here, under this unit's limits
        if ! new=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
            --no-write-lock-file --print-out-paths --out-link "$roots/$os.next" \
            "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.$attribute"); then
          echo "$os: the build failed; the image ready before stays"
          kept "$os" failed "the build failed"
          continue
        fi
        if [ "$new" = "$old" ] && [ -e "$dir/$os.qcow2" ]; then
          built "$os"
          say "$os" ready
          unlink "$roots/$os.next"
          continue
        fi
        if [ ! -e "$new/$os.qcow2" ]; then
          echo "$os: no $os.qcow2 in $new"
          kept "$os" failed "the build made no disk"
          unlink "$roots/$os.next"
          continue
        fi
        ln -sfn "$new" "$roots/$os"
        unlink "$roots/$os.next"
        ln -sfn "$(readlink -f "$new/$os.qcow2")" "$dir/$os.qcow2.new"
        mv -T "$dir/$os.qcow2.new" "$dir/$os.qcow2"
        built "$os"
        echo "$os: ready, $new"
        say "$os" ready
        # the one before: the computers made from it have their own copy
        if [ -n "$old" ] && [ "$old" != "$new" ]; then
          NIX_REMOTE=local nix-store --delete "$old" || true
        fi
      done
    '';
  };
  check = pkgs.writeShellApplication {
    name = "commonty-compute-images-pinned";
    runtimeInputs = with pkgs; [ coreutils jq ];
    # the shared functions are not all called here
    excludeShellChecks = [ "SC2317" "SC2329" ];
    text = ''
      rev=${toString b.revision}
      dir=${b.dir}
      ${say "computers"}
      ${pinned}
      if unpinned games; then
        # it has none ready any more (kept)
        if [ -e "$builds/computers-games.ready" ]; then unlink "$builds/computers-games.ready"; fi
        say games waiting "this release's image is not built yet"
      fi
    '';
  };
in
{
  options.commonty.compute.imageBuild = {
    revision = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The revision the images are built from (core/compute/images/pin.json); none are built without one.";
    };
    images = lib.mkOption {
      type = lib.types.listOf (lib.types.enum (builtins.attrNames known));
      default = [ "nixos" "games" ];
    };
    dir = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/commonty-compute-images";
      description = "Where the ready images are, one <os>.qcow2 each.";
    };
    cpus = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
    };
    memoryGiB = lib.mkOption {
      type = lib.types.ints.positive;
      default = 3;
    };
  };

  config = lib.mkIf (cfg.enable && b.revision != null) {
    systemd.tmpfiles.rules = [ "d ${b.dir} 0755 root root -" ];
    systemd.services.commonty-compute-images = {
      description = "Build this box's remote-computer OS images from the pinned image revision";
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      restartIfChanged = false;
      serviceConfig = {
        Type = "oneshot";
        # "-": a build that fails never marks the box unhealthy
        ExecStart = "-${lib.getExe script}";
        # idle: storage, git and mail come first
        Nice = 19;
        IOSchedulingClass = "idle";
        CPUSchedulingPolicy = "idle";
        CPUQuota = "${toString (100 * b.cpus)}%";
        MemoryHigh = "${toString b.memoryGiB}G";
        MemoryMax = "${toString (b.memoryGiB + 1)}G";
      };
    };
    systemd.services.commonty-compute-images-pinned = lib.mkIf (lib.elem "games" b.images) {
      description = "Offer new game servers only the pinned revision's image";
      wantedBy = [ "multi-user.target" ];
      # both read which images there are
      before = [ "commonty-control.service" "commonty-compute.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        # "-": as the builder's
        ExecStart = "-${lib.getExe check}";
      };
    };
    systemd.timers.commonty-compute-images = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = "10min";
        OnUnitInactiveSec = "6h";
      };
    };
  };
}
