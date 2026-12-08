# The box's CI runner images (docs/design/ci.md, Runner images). For now each
# box builds its own from the release's signed revision: boxes do not share
# builds. The catalog is keyed by each image file's SHA-256 and records where
# the image came from, so taking signed, hash-pinned images from a Commonty
# release later only changes the source.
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
  };
  system = pkgs.stdenv.hostPlatform.system;
  wanted = lib.concatMapStringsSep " " (n: "${n}:${known.${n}.attribute}:${toString known.${n}.disk}") img.build;
  script = pkgs.writeShellApplication {
    name = "commonty-ci-images";
    runtimeInputs = with pkgs; [ nix coreutils findutils jq qemu_kvm gawk ];
    text = ''
      # never fails the unit: an image not ready leaves its jobs waiting
      rev=${img.revision}
      out=${img.installedDir}
      roots=${img.rootsDir}
      mkdir -p "$out" "$roots/hashes"
      catalog=$out/images.json
      keep="${lib.concatStringsSep " " img.build}"
      [ -s "$catalog" ] || echo '{}' > "$catalog"
      for entry in ${wanted}; do
        IFS=: read -r name attribute disk <<< "$entry"
        # keep a quarter of the store's disk free once the image is in
        read -r size avail < <(df --output=size,avail -B1G /nix | tail -1)
        if (( (avail - disk) * 4 < size )); then
          echo "$name: not built, it would leave less than a quarter of the disk free"
          continue
        fi
        # the version kept before, if any (readlink -f would name a link
        # that is not there yet, and then the new image itself)
        old=""
        [ -L "$roots/$name" ] && old=$(readlink "$roots/$name")
        # local store: the build runs here, under this unit's limits
        if ! new=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
            --no-write-lock-file --print-out-paths --out-link "$roots/$name" \
            "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.$attribute"); then
          echo "$name: the build failed; its jobs wait"
          continue
        fi
        file=$(find -L "$new" -name '*.qcow2' | head -1)
        [ -n "$file" ] || { echo "$name: no disk in $new"; continue; }
        # the SHA-256 of a store path's file never changes: hashed once
        cache=$roots/hashes/$(basename "$new")
        [ -s "$cache" ] || sha256sum "$file" | cut -d' ' -f1 > "$cache"
        hash=$(cat "$cache")
        vsize=$(qemu-img info --output=json "$file" | jq '."virtual-size"')
        jq --arg h "$hash" --arg n "$name" --arg p "$file" --argjson v "$vsize" \
           --arg rev "$rev" --arg a "checks.${system}.$attribute" '
          with_entries(select(.value.name != $n)) + {($h): {
            name: $n, path: $p, os: "Linux", architecture: "X86_64", virtual_size: $v,
            source: {built: {revision: $rev, attribute: $a}}}}' "$catalog" > "$catalog.new"
        chmod 0644 "$catalog.new"
        mv "$catalog.new" "$catalog"
        echo "$name: ready, $hash"
        # the version before is no longer named: its disk goes back
        if [ -n "$old" ] && [ "$old" != "$new" ] && [ ! -L "$old" ]; then
          rm -f "$roots/hashes/$(basename "$old")"
          NIX_REMOTE=local nix-store --delete "$old" || true
        fi
      done
      # images no longer wanted leave the catalog and the store
      for link in "$roots"/*; do
        name=$(basename "$link")
        [ "$name" = hashes ] && continue
        [[ " $keep " == *" $name "* ]] && continue
        target=$(readlink -f "$link")
        jq --arg n "$name" 'with_entries(select(.value.name != $n))' "$catalog" > "$catalog.new"
        chmod 0644 "$catalog.new"; mv "$catalog.new" "$catalog"
        rm -f "$link" "$roots/hashes/$(basename "$target")"
        NIX_REMOTE=local nix-store --delete "$target" || true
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
      description = "The release's signed revision the images are built from; none (a dirty build) builds none.";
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
      systemd.tmpfiles.rules = [ "d ${img.installedDir} 0755 root root -" ];
    }
    (lib.mkIf (img.build != [ ] && img.revision != null) {
      systemd.tmpfiles.rules = [ "d ${img.rootsDir} 0700 root root -" ];
      systemd.services.commonty-ci-images = {
        description = "Build this box's CI runner images from its release";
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
