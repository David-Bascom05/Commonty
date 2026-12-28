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
    ubuntu-slim = { attribute = "ci-image-ubuntu-slim"; disk = 20; };
    android = { attribute = "ci-image-android"; disk = 40; };
    # GitHub's full ubuntu-24.04 (core/ci/images/ubuntu-full): its layers,
    # the downloads it replays and one stage's work at a time
    ubuntu-full = { attribute = "ci-image-ubuntu-full"; disk = 120; };
    # built outside the store by a builder from the pin (the box's own
    # licence goes into it): core/ci/images/windows
    windows = { attribute = "ci-windows-builder"; disk = 40; };
    # what Commonty's own Windows jobs use, on the box's own Windows
    # (core/ci/images/windows-lean): a base of its own, the stages replayed
    # over it, and the flattened image beside them for a while
    windows-lean = { attribute = "ci-windows-lean-builder"; disk = 100; };
  };
  # the memory an image's build takes: the full Ubuntu image boots a 3.5 GiB
  # VM (with swap) to build each layer, Windows Setup asks for 4 GiB. A job's
  # disk is a thin overlay, so no image needs scratch for its disk
  needs = {
    ubuntu-full = { buildMemoryGiB = 5; };
    windows = { buildMemoryGiB = 5; };
    windows-lean = { buildMemoryGiB = (import ./capability.nix { inherit lib; }).windowsLeanBuildGiB; };
  };
  system = pkgs.stdenv.hostPlatform.system;
  say = import ../images/say.nix;
  wanted = lib.concatMapStringsSep " " (n: "${n}:${known.${n}.attribute}:${toString known.${n}.disk}")
    (builtins.filter (n: n != "windows" && n != "windows-lean") img.build);
  # Windows: the builder is a store path, the image is not (the box's own
  # OEM key installed and activated it); readable by the CI user only
  windows = lib.optionalString (builtins.elem "windows" img.build) ''
    mkdir -p "$roots/windows"
    read -r size avail < <(df --output=size,avail -B1G ${img.rootsDir} | tail -1)
    builder=""
    if (( (avail - ${toString known.windows.disk}) * 4 < size )); then
      echo "windows: not built, it would leave less than a quarter of the disk free"
    elif ! builder=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
        --no-write-lock-file --print-out-paths --out-link "$roots/windows/builder.next" \
        "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.ci-windows-builder"); then
      echo "windows: the builder did not build"
      builder=""
    fi
    if [ -n "$builder" ] && ! room ${toString img.memoryGiB}; then
      echo "windows: not built now, computers hold the memory"
      builder=""
    fi
    if [ -n "$builder" ] && [ "$builder" != "$(readlink "$roots/windows/builder" 2>/dev/null)" ]; then
      work=$roots/windows/work
      rm -rf "$work"
      if KEY=msdm OUT=$work SECRET_DIR=/run MEMORY=${toString (img.memoryGiB * 1024 - 512)} CPUS=${toString img.cpus} "$builder"; then
        file=/var/lib/commonty-ci-windows/image-$(date +%s).qcow2
        mv "$work/disk.qcow2" "$file"
        chgrp commonty-ci "$file" && chmod 0640 "$file"
        hash=$(sha256sum "$file" | cut -d' ' -f1)
        vsize=$(qemu-img info --output=json "$file" | jq '."virtual-size"')
        old=$(jq -r 'to_entries[] | select(.value.name == "windows" and (.value.previous | not)) | .value.path' "$catalog")
        jq --arg h "$hash" --arg p "$file" --argjson v "$vsize" --arg rev "$rev" --argjson g "$pinned" '
          with_entries(select(.value.name != "windows" or .value.previous == false))
          | map_values(if .name == "windows" then .previous = true else . end)
          + {($h): {name: "windows", path: $p, os: "Windows", architecture: "X86_64", virtual_size: $v,
            source: {built: {revision: $rev, attribute: "ci-windows-builder"}}, guest_protocol: $g, previous: false}}' \
          "$catalog" > "$catalog.new"
        put
        echo "windows: ready, $hash ($(sed -n 2,3p "$work/status.txt" | tr '\n' ' '))"
        # the one before the previous is named by nothing now
        for f in /var/lib/commonty-ci-windows/image-*.qcow2; do
          [ "$f" = "$file" ] || [ "$f" = "$old" ] || rm -f "$f"
        done
        ln -sfn "$builder" "$roots/windows/builder"
      else
        echo "windows: $(head -1 "$work/status.txt" 2>/dev/null || echo 'the install did not finish'); the image ready before stays"
      fi
      rm -rf "$work"
    fi
    if [ -L "$roots/windows/builder.next" ]; then unlink "$roots/windows/builder.next"; fi
  '';
  # the lean image: the base installed with the box's own key as for
  # `windows`, with the stage hook under a key made for this build (never
  # written but in the root-only work directory, gone with it), the stages
  # replayed from the lock, checked from outside, then flattened into one
  # image readable by the CI user only
  windowsLean = lib.optionalString (builtins.elem "windows-lean" img.build) ''
    mkdir -p "$roots/windows-lean"
    read -r size avail < <(df --output=size,avail -B1G ${img.rootsDir} | tail -1)
    base="" lean=""
    # the rest of what makes a box able to run Windows VMs (capability.nix)
    if [ ! -c /dev/kvm ] || ! grep -qwE 'vmx|svm' /proc/cpuinfo; then
      echo "windows-lean: not built, this box runs no VMs (KVM with VMX or SVM)"
      say windows-lean cannot "this box runs no VMs (KVM with VMX or SVM)"
    elif [ ! -e /sys/firmware/acpi/tables/MSDM ]; then
      echo "windows-lean: not built, the box has no Windows licence of its own (MSDM)"
      say windows-lean cannot "the box has no Windows licence of its own"
    elif (( (avail - ${toString known.windows-lean.disk}) * 4 < size )); then
      echo "windows-lean: not built, it would leave less than a quarter of the disk free"
      kept windows-lean waiting "it would leave less than a quarter of the disk free"
    elif ! base=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
        --no-write-lock-file --print-out-paths --out-link "$roots/windows-lean/base.next" \
        "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.ci-windows-builder") \
      || ! lean=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
        --no-write-lock-file --print-out-paths --out-link "$roots/windows-lean/builder.next" \
        "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.ci-windows-lean-builder"); then
      echo "windows-lean: the builders did not build"
      kept windows-lean failed "the builders did not build"
      lean=""
    fi
    if [ -n "$lean" ] && [ "$lean" = "$(readlink "$roots/windows-lean/builder" 2>/dev/null)" ]; then
      say windows-lean ready
    fi
    if [ -n "$lean" ] && ! room ${toString img.memoryGiB}; then
      echo "windows-lean: not built now, computers hold the memory"
      kept windows-lean waiting "the computers running here hold the memory"
      lean=""
    fi
    if [ -n "$lean" ] && [ "$lean" != "$(readlink "$roots/windows-lean/builder" 2>/dev/null)" ]; then
      say windows-lean building
      work=$roots/windows-lean/work
      rm -rf "$work"
      mkdir -p "$work/base"
      chmod 0700 "$work"
      (umask 077; head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$work/base/stage.key")
      if KEY=msdm STAGES=$(cat "$work/base/stage.key") OUT=$work/base SECRET_DIR=/run \
          MEMORY=${toString (img.memoryGiB * 1024 - 512)} CPUS=${toString img.cpus} "$base" \
        && MEM=${toString (img.memoryGiB * 1024 - 512)} CPUS=${toString img.cpus} "$lean" "$work/stages" "$work/base"; then
        file=/var/lib/commonty-ci-windows/lean-$(date +%s).qcow2
        last=$(find "$work/stages" -maxdepth 1 -name 'stage-*' | sort -t- -k2 -n | tail -1)
        qemu-img convert -O qcow2 "$last/disk.qcow2" "$file"
        chgrp commonty-ci "$file" && chmod 0640 "$file"
        hash=$(sha256sum "$file" | cut -d' ' -f1)
        vsize=$(qemu-img info --output=json "$file" | jq '."virtual-size"')
        old=$(jq -r 'to_entries[] | select(.value.name == "windows-lean" and (.value.previous | not)) | .value.path' "$catalog")
        jq --arg h "$hash" --arg p "$file" --argjson v "$vsize" --arg rev "$rev" --argjson g "$pinned" '
          with_entries(select(.value.name != "windows-lean" or .value.previous == false))
          | map_values(if .name == "windows-lean" then .previous = true else . end)
          + {($h): {name: "windows-lean", path: $p, os: "Windows", architecture: "X86_64", virtual_size: $v,
            source: {built: {revision: $rev, attribute: "ci-windows-lean-builder"}}, guest_protocol: $g, previous: false}}' \
          "$catalog" > "$catalog.new"
        put
        echo "windows-lean: ready, $hash"
        say windows-lean ready
        for f in /var/lib/commonty-ci-windows/lean-*.qcow2; do
          [ "$f" = "$file" ] || [ "$f" = "$old" ] || rm -f "$f"
        done
        ln -sfn "$lean" "$roots/windows-lean/builder"
      else
        echo "windows-lean: $(head -1 "$work/base/status.txt" 2>/dev/null || echo 'the build did not finish'); the image ready before stays"
        kept windows-lean failed "$(head -1 "$work/base/status.txt" 2>/dev/null || echo 'the build did not finish')"
      fi
      rm -rf "$work"
    fi
    for l in base.next builder.next; do
      if [ -L "$roots/windows-lean/$l" ]; then unlink "$roots/windows-lean/$l"; fi
    done
  '';
  script = pkgs.writeShellApplication {
    name = "commonty-ci-images";
    runtimeInputs = with pkgs; [ nix coreutils findutils jq qemu_kvm gawk gnused gnugrep ];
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
      ${say "ci"}
      put() {
        chmod 0644 "$catalog.new"
        mv "$catalog.new" "$catalog"
      }
      # a store path named by nothing any more: its disk goes back
      release() {
        unlink "$roots/hashes/$(basename "$1")" 2>/dev/null || true
        NIX_REMOTE=local nix-store --delete "$1" || true
      }
      # an image whose guest speaks another protocol than this host's stays
      # listed until the next of its name is built; no host runs it (adapter.rs,
      # ready_images)
      if [ "$pinned" != "$host" ]; then
        echo "the pinned images speak guest protocol $pinned, this host $host: none built"
        exit 0
      fi
      # shellcheck disable=SC2043 # a box may build one image
      for entry in ${wanted}; do
        IFS=: read -r name attribute disk <<< "$entry"
        # keep a quarter of the store's disk free once the image is in
        read -r size avail < <(df --output=size,avail -B1G /nix | tail -1)
        if (( (avail - disk) * 4 < size )); then
          echo "$name: not built, it would leave less than a quarter of the disk free"
          kept "$name" waiting "it would leave less than a quarter of the disk free"
          continue
        fi
        if ! room ${toString img.memoryGiB}; then
          echo "$name: not built now, computers hold the memory"
          kept "$name" waiting "the computers running here hold the memory"
          continue
        fi
        say "$name" building
        # the version ready now, if any (readlink -f would name a link that
        # is not there yet, and then the new image itself)
        old=""
        [ -L "$roots/$name" ] && old=$(readlink "$roots/$name")
        # local store: the build runs here, under this unit's limits
        if ! new=$(NIX_REMOTE=local nix --extra-experimental-features 'nix-command flakes' build \
            --no-write-lock-file --print-out-paths --out-link "$roots/$name.next" \
            "https://github.com/David-Bascom05/Commonty/archive/$rev.tar.gz#checks.${system}.$attribute"); then
          echo "$name: the build failed; the image ready before stays"
          kept "$name" failed "the build failed"
          continue
        fi
        # built already, and listed
        if [ "$new" = "$old" ] && jq -e --arg n "$name" --arg p "$new/" --argjson g "$pinned" \
            'any(.[]; .name == $n and (.previous | not) and .guest_protocol == $g and (.path | startswith($p)))' "$catalog" >/dev/null; then
          say "$name" ready
          unlink "$roots/$name.next"
          continue
        fi
        file=$(find -L "$new" -name '*.qcow2' | head -1)
        [ -n "$file" ] || { echo "$name: no disk in $new"; kept "$name" failed "the build made no disk"; continue; }
        # the SHA-256 of a store path's file never changes: hashed once
        cache=$roots/hashes/$(basename "$new")
        [ -s "$cache" ] || sha256sum "$file" | cut -d' ' -f1 > "$cache"
        hash=$(cat "$cache")
        vsize=$(qemu-img info --output=json "$file" | jq '."virtual-size"')
        # the engines it boots on, as its build says; QEMU alone otherwise
        engines='["qemu"]'
        if [ -f "$new/engines.json" ] && jq -e 'type == "array" and all(. == "qemu" or . == "cloud-hypervisor")' "$new/engines.json" >/dev/null; then
          engines=$(jq -c . "$new/engines.json")
        fi
        oldfile=""
        [ -n "$old" ] && oldfile=$(find -L "$old" -name '*.qcow2' | head -1)
        # the new one answers for the name; the one before stays, marked
        # previous, until the next is ready, so jobs that took it find it
        jq --arg h "$hash" --arg n "$name" --arg p "$file" --argjson v "$vsize" --arg old "$oldfile" \
           --arg rev "$rev" --arg a "checks.${system}.$attribute" --argjson g "$pinned" --argjson e "$engines" '
          with_entries(select(.value.name != $n or ($old != "" and .value.path == $old)))
          | map_values(if .name == $n then .previous = true else . end)
          + {($h): {
            name: $n, path: $p, os: "Linux", architecture: "X86_64", virtual_size: $v,
            source: {built: {revision: $rev, attribute: $a}}, guest_protocol: $g, previous: false, engines: $e}}' \
          "$catalog" > "$catalog.new"
        put
        echo "$name: ready, $hash"
        say "$name" ready
        # the same one, listed again: it replaces none
        if [ "$new" = "$old" ]; then
          unlink "$roots/$name.next"
          continue
        fi
        # the version before the previous one is named by nothing now
        if [ -L "$roots/$name.previous" ]; then
          before=$(readlink "$roots/$name.previous")
          if [ "$before" != "$old" ] && [ "$before" != "$new" ]; then release "$before"; fi
        fi
        if [ -n "$old" ]; then ln -sfn "$old" "$roots/$name.previous"; fi
        ln -sfn "$new" "$roots/$name"
        unlink "$roots/$name.next"
      done
      ${windows}
      ${windowsLean}
      # images no longer wanted leave the catalog and the store
      for link in "$roots"/*; do
        name=$(basename "$link")
        [ -L "$link" ] || continue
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
        assertion = img.memoryGiB >= needs.${name}.buildMemoryGiB;
        message = "the ${name} image needs ${toString needs.${name}.buildMemoryGiB} GiB to build in (ci.images.memoryGiB)";
      }) (builtins.filter (n: needs ? ${n}) img.build);
      systemd.tmpfiles.rules = [ "d ${img.installedDir} 0755 root root -" ];
    }
    (lib.mkIf (img.build != [ ] && img.revision != null) {
      systemd.tmpfiles.rules = [ "d ${img.rootsDir} 0700 root root -" ]
        # the Windows image is no store path: the CI user reads it here
        ++ lib.optional (builtins.elem "windows" img.build || builtins.elem "windows-lean" img.build)
          "d /var/lib/commonty-ci-windows 0750 root commonty-ci -";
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
