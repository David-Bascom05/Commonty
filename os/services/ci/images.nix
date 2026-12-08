# The box's CI runner images (docs/design/ci.md, Runner images). For now each
# box builds its own (boxes do not share builds), from the image revision
# pinned in the signed release (core/ci/images/pin.json), so an OS release
# that leaves the images alone rebuilds none. The catalog is keyed by each
# image file's SHA-256 and records where the image came from, so taking
# signed, hash-pinned images from a Commonty release later only changes the
# source.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.ci;
  img = cfg.images;
  # name: the flake check that builds it, and the disk it may take (GiB,
  # an upper bound used for the free-space check)
  known = {
    nixos = { attribute = "ci-image-nixos"; disk = 8; };
    commonty = { attribute = "ci-image-commonty"; disk = 12; };
    ubuntu-slim = { attribute = "ci-image-ubuntu-slim"; disk = 14; };
    android = { attribute = "ci-image-android"; disk = 40; };
    # GitHub's full ubuntu-24.04 (core/ci/images/ubuntu-full): its layers,
    # the downloads it replays and one stage's work at a time
    ubuntu-full = { attribute = "ci-image-ubuntu-full"; disk = 120; };
  };
  # what a box must give to offer an image (an opt-in by capacity): the full
  # Ubuntu image boots a 3.5 GiB VM (with swap) to build each layer, and its jobs need
  # their scratch for an 80 GiB disk (core/ci/workflow/src/images.rs)
  needs = {
    ubuntu-full = { scratchGiB = 176; buildMemoryGiB = 5; };
  };
  system = pkgs.stdenv.hostPlatform.system;
  wanted = lib.concatMapStringsSep " " (n: "${n}:${known.${n}.attribute}:${toString known.${n}.disk}") img.build;
  script = pkgs.writeShellApplication {
    name = "commonty-ci-images";
    runtimeInputs = with pkgs; [ nix coreutils findutils jq qemu_kvm gawk ];
    text = ''
      # never fails the unit: an image not ready leaves its jobs waiting
      rev=${img.revision}
      pinned=${toString img.guestProtocol}
      host=$(${lib.getExe cfg.package} guest-protocol)
      out=${img.installedDir}
      roots=${img.rootsDir}
      mkdir -p "$out" "$roots/hashes"
      catalog=$out/images.json
      keep="${lib.concatStringsSep " " img.build}"
      [ -s "$catalog" ] || echo '{}' > "$catalog"
      put() {
        chmod 0644 "$catalog.new"
        mv "$catalog.new" "$catalog"
      }
      # a store path named by nothing any more: its disk goes back
      release() {
        unlink "$roots/hashes/$(basename "$1")" 2>/dev/null || true
        NIX_REMOTE=local nix-store --delete "$1" || true
      }
      # images whose guest speaks another protocol than this host's go
      jq --argjson g "$host" 'with_entries(select(.value.guest_protocol == $g))' "$catalog" > "$catalog.new"
      put
      if [ "$pinned" != "$host" ]; then
        echo "the pinned images speak guest protocol $pinned, this host $host: none built"
        exit 0
      fi
      for entry in ${wanted}; do
        IFS=: read -r name attribute disk <<< "$entry"
        # keep a quarter of the store's disk free once the image is in
        read -r size avail < <(df --output=size,avail -B1G /nix | tail -1)
        if (( (avail - disk) * 4 < size )); then
          echo "$name: not built, it would leave less than a quarter of the disk free"
          continue
        fi
        # the version ready now, if any (readlink -f would name a link that
        # is not there yet, and then the new image itself)
        old=""
        [ -L "$roots/$name" ] && old=$(readlink "$roots/$name")
        # local store: the build runs here, under this unit's limits
        if ! new=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
            --no-write-lock-file --print-out-paths --out-link "$roots/$name.next" \
            "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.$attribute"); then
          echo "$name: the build failed; the image ready before stays"
          continue
        fi
        if [ "$new" = "$old" ]; then
          unlink "$roots/$name.next"
          continue
        fi
        file=$(find -L "$new" -name '*.qcow2' | head -1)
        [ -n "$file" ] || { echo "$name: no disk in $new"; continue; }
        # the SHA-256 of a store path's file never changes: hashed once
        cache=$roots/hashes/$(basename "$new")
        [ -s "$cache" ] || sha256sum "$file" | cut -d' ' -f1 > "$cache"
        hash=$(cat "$cache")
        vsize=$(qemu-img info --output=json "$file" | jq '."virtual-size"')
        oldfile=""
        [ -n "$old" ] && oldfile=$(find -L "$old" -name '*.qcow2' | head -1)
        # the new one answers for the name; the one before stays, marked
        # previous, until the next is ready, so jobs that took it find it
        jq --arg h "$hash" --arg n "$name" --arg p "$file" --argjson v "$vsize" --arg old "$oldfile" \
           --arg rev "$rev" --arg a "checks.${system}.$attribute" --argjson g "$pinned" '
          with_entries(select(.value.name != $n or ($old != "" and .value.path == $old)))
          | map_values(if .name == $n then .previous = true else . end)
          + {($h): {
            name: $n, path: $p, os: "Linux", architecture: "X86_64", virtual_size: $v,
            source: {built: {revision: $rev, attribute: $a}}, guest_protocol: $g, previous: false}}' \
          "$catalog" > "$catalog.new"
        put
        echo "$name: ready, $hash"
        # the version before the previous one is named by nothing now
        if [ -L "$roots/$name.previous" ]; then
          before=$(readlink "$roots/$name.previous")
          if [ "$before" != "$old" ] && [ "$before" != "$new" ]; then release "$before"; fi
        fi
        if [ -n "$old" ]; then ln -sfn "$old" "$roots/$name.previous"; fi
        ln -sfn "$new" "$roots/$name"
        unlink "$roots/$name.next"
      done
      # images no longer wanted leave the catalog and the store
      for link in "$roots"/*; do
        name=$(basename "$link")
        [ "$name" = hashes ] && continue
        base=''${name%.previous}
        base=''${base%.next}
        [[ " $keep " == *" $base "* ]] && continue
        target=$(readlink "$link")
        jq --arg n "$base" 'with_entries(select(.value.name != $n))' "$catalog" > "$catalog.new"
        put
        unlink "$link"
        release "$target"
      done
    '';
  };
in
{
  options.commonty.ci.images = {
    build = lib.mkOption {
      type = lib.types.listOf (lib.types.enum (builtins.attrNames known));
      default = [ ];
      description = "The runner images this box builds and offers.";
    };
    revision = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The revision the images are built from: the pin (core/ci/images/pin.json), so an OS release that leaves the images alone rebuilds none.";
    };
    guestProtocol = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
      description = "The guest protocol the pinned revision's images speak (core/ci/images/pin.json); a host takes only images of its own.";
    };
    installedDir = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/commonty-ci-installed";
      description = "The box's run-time additions the CI user reads: the ready images' catalog and the box's target key.";
    };
    rootsDir = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/commonty-ci-images";
    };
    cpus = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
      description = "Cores the image builds may use at most (they run at idle priority besides).";
    };
    memoryGiB = lib.mkOption {
      type = lib.types.ints.positive;
      default = 3;
    };
  };

  config = lib.mkIf cfg.enable (lib.mkMerge [
    {
      assertions = map (name: {
        assertion = (cfg.installed.maximum_scratch_bytes or 0) >= needs.${name}.scratchGiB * 1073741824
          && img.memoryGiB >= needs.${name}.buildMemoryGiB;
        message = "the ${name} image needs ${toString needs.${name}.scratchGiB} GiB of job scratch (ci.scratchGiB) and ${toString needs.${name}.buildMemoryGiB} GiB to build in (ci.buildMemoryGiB)";
      }) (builtins.filter (n: needs ? ${n}) img.build);
      systemd.tmpfiles.rules = [ "d ${img.installedDir} 0755 root root -" ];
    }
    (lib.mkIf (img.build != [ ] && img.revision != null) {
      systemd.tmpfiles.rules = [ "d ${img.rootsDir} 0700 root root -" ];
      systemd.services.commonty-ci-images = {
        description = "Build this box's CI runner images from the pinned image revision";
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
          CPUQuota = "${toString (100 * cfg.images.cpus)}%";
          MemoryHigh = "${toString cfg.images.memoryGiB}G";
          MemoryMax = "${toString (cfg.images.memoryGiB + 1)}G";
        };
      };
      systemd.timers.commonty-ci-images = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnActiveSec = "10min";
          OnUnitInactiveSec = "6h";
        };
      };
    })
  ]);
}
