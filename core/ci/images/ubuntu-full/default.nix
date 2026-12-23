# The full Ubuntu image (`runs-on: ubuntu-latest`, `ubuntu-24.04`):
# GitHub's own build of ubuntu-24.04 (actions/runner-images, its Packer
# template and install scripts, unchanged) on Canonical's Ubuntu 24.04 cloud
# image, rebuilt without the internet. Its network is a lock: every request
# GitHub's scripts made when the lock was recorded (record.sh), answered
# with the same bytes (replay.py), each large file fetched again from where
# it came and checked by its SHA-256, the rest from one pinned, hashed
# bundle. The disk is a chain of qcow2 layers, one per stage of the
# template (plan.sh); the last one, ours, makes it a runner guest.
{
  pkgs,
  lib,
  # GitHub's finished disk as published (stored.sh), for the test alone; null
  # while none is
  storedPin ? if builtins.pathExists ./stored.json then lib.importJSON ./stored.json else null,
  ...
}:
let
  # Ubuntu's packages from the snapshot, or the same file from Launchpad
  ubuntuFetch = pkgs.callPackage ../ubuntu-fetch.nix { };
  source = lib.importJSON ./source.json;
  lock = if builtins.pathExists ./lock.json then lib.importJSON ./lock.json else null;
  runnerImages = pkgs.fetchFromGitHub {
    owner = "actions";
    repo = "runner-images";
    inherit (source.runner_images) rev hash;
  };
  base = pkgs.fetchurl { inherit (source.base) url hash; };
  python = pkgs.python3.withPackages (ps: [ ps.cryptography ]);

  # cloud-init (NoCloud): the provisioning unit that runs each stage's payload
  seed = pkgs.runCommand "ubuntu-full-seed" { nativeBuildInputs = [ pkgs.dosfstools pkgs.mtools ]; } ''
    cat > meta-data <<'EOF'
    instance-id: commonty-ubuntu-full
    local-hostname: runnervm
    EOF
    cat > user-data <<'EOF'
    #cloud-config
    write_files:
      - path: /etc/systemd/system/commonty-provision.service
        content: |
          [Unit]
          Description=Commonty image build: one stage of the provisioning
          After=network-online.target
          Wants=network-online.target
          ConditionPathExists=/dev/disk/by-id/virtio-commonty-payload
          [Service]
          Type=oneshot
          ExecStartPre=/bin/sh -c 'rm -rf /run/commonty-payload && mkdir -p /run/commonty-payload && tar -xf /dev/disk/by-id/virtio-commonty-payload -C /run/commonty-payload'
          ExecStart=/bin/bash /run/commonty-payload/run.sh
          ExecStopPost=/bin/sh -c 'grep -qa COMMONTY-STATUS /dev/disk/by-id/virtio-commonty-status || { echo COMMONTY-STATUS 99 > /dev/disk/by-id/virtio-commonty-status; sync; systemctl poweroff --force; }'
          StandardOutput=journal+console
          TimeoutStartSec=infinity
          [Install]
          WantedBy=multi-user.target
    runcmd:
      - [systemctl, daemon-reload]
      - [systemctl, enable, commonty-provision.service]
      - [systemctl, start, --no-block, commonty-provision.service]
    EOF
    mkfs.vfat -n CIDATA -i 434d5459 -C $out 2048 >/dev/null
    mcopy -m -i $out meta-data user-data ::
  '';

  payload = pkgs.runCommand "ubuntu-full-payload" { } ''
    mkdir -p $out/runner-images/helpers
    cp -r ${runnerImages}/images $out/runner-images/
    cp -r ${runnerImages}/helpers/software-report-base $out/runner-images/helpers/
    chmod -R u+w $out
    install -m755 ${./run.sh} $out/run.sh
    install -m644 ${./plan.sh} $out/plan.sh
    install -m644 ${./dns.py} $out/dns.py
    install -m755 ${./keyscan.sh} $out/keyscan.sh
    install -m644 ${./known_hosts} $out/known_hosts
    echo ${source.image_version} > $out/image-version
    echo ${source.apt_snapshot} > $out/apt-snapshot
  '';

  common = ''
    export PAYLOAD=${payload} SEED=${seed} REPLAY=${./replay.py} PYTHON=${python}/bin/python3
    export SOCAT=${lib.getExe pkgs.socat} QEMU_DIR=${pkgs.qemu_kvm}/bin
    export SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
  '';

  # record.sh: GitHub's build once with the internet, every request kept
  record = pkgs.writeShellScript "ubuntu-full-record" ''
    set -euo pipefail
    dir=$1; from=''${2:-1}; to=''${3:-${toString source.stages}}
    ${common}
    export MODE=record MEM=''${MEM:-4608} CPUS=''${CPUS:-6}
    for s in $(seq "$from" "$to"); do
      d=$dir/stage-$s
      [ -e "$d/disk.qcow2" ] && { echo "$d already recorded"; exit 1; }
      mkdir -p "$d"
      if [ "$s" = 1 ]; then base=${base}; size=${source.disk}; else base=$dir/stage-$((s - 1))/disk.qcow2; size=; fi
      date +%s > "$d/time"
      STAGE=$s BASE=$base WORK=$d/disk.qcow2 SIZE=$size RECORD=$d/record RESULTS=$d/results \
        bash ${./stage-vm.sh} 2>&1 | tee "$d/console.log"
    done
  '';

  # the lock's network: large bodies fetched again from where they came,
  # everything else from the bundle
  # a registry blob: named by its digest, read with the registry's
  # anonymous pull token (the challenge on a first try names where to get it)
  ociBlob = sha: url: pkgs.runCommand "ubuntu-full-oci-${builtins.substring 0 12 sha}" {
    nativeBuildInputs = [ pkgs.curl pkgs.jq ];
    outputHashAlgo = "sha256";
    outputHash = sha;
    outputHashMode = "flat";
    SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
    inherit url;
  } ''
    challenge=$(curl -sS -o /dev/null -D - "$url" | tr -d '\r' | sed -n 's/^[Ww][Ww][Ww]-[Aa]uthenticate: Bearer //p')
    auth=()
    if [ -n "$challenge" ]; then
      field() { sed -n "s/.*$1=\"\([^\"]*\)\".*/\1/p" <<< "$challenge"; }
      token=$(curl -sSfG "$(field realm)" --data-urlencode "service=$(field service)" \
        --data-urlencode "scope=$(field scope)" | jq -r '.token // .access_token')
      auth=(-H "Authorization: Bearer $token")
    fi
    curl -sSfL --retry 3 "''${auth[@]}" -o $out "$url"
  '';
  fetched = f:
    let sha = builtins.elemAt f 0; url = builtins.elemAt f 2; in
    if builtins.elemAt f 3 == "oci" then ociBlob sha url
    else ubuntuFetch { inherit url; sha256 = sha; name = "ubuntu-full-${builtins.substring 0 12 sha}"; };
  downloads = pkgs.runCommand "ubuntu-full-downloads" {
    passAsFile = [ "links" ];
    links = lib.concatMapStrings (f: "${builtins.elemAt f 0} ${fetched f}\n") lock.fetch;
  } ''
    mkdir $out
    while read -r sha path; do ln -s "$path" "$out/$sha"; done < "$linksPath"
  '';
  bundle = pkgs.runCommand "ubuntu-full-bundle" { nativeBuildInputs = [ pkgs.zstd ]; } ''
    mkdir $out
    zstd -dc ${pkgs.fetchurl { inherit (lock.bundle) url hash; name = "ubuntu-full-bundle.tar.zst"; }} | tar -x -C $out
  '';

  # one stage: the disk so far, booted, provisioned, and what it wrote kept
  # as a compressed qcow2 over it
  stage = n: previous: payload': stageWith "${bundle}/blobs ${downloads}${lib.optionalString (n > source.stages) " ${served}/blobs"}" n previous payload';
  stageWith = blobs: n: previous: payload': pkgs.runCommand "ubuntu-full-stage-${toString n}" {
    requiredSystemFeatures = [ "kvm" ];
    nativeBuildInputs = [ pkgs.gnutar pkgs.coreutils ];
  } ''
    ${common}
    export PAYLOAD=${payload'} MODE=replay STAGE=${toString n} BASE=${previous} WORK=$TMPDIR/work.qcow2
    export SIZE=${if n == 1 then source.disk else ""} MEM=3584 CPUS=$NIX_BUILD_CORES
    # ours (the last stage) asks the network for nothing
    export INDEX=${if n > source.stages then "${served}/index.json" else "${bundle}/index-${toString n}.json"}
    export BLOBS="${blobs}"
    export TIME=${toString (lock.time.${toString n} or 1765152000)} RESULTS=$out/results
    mkdir -p $out
    bash ${./stage-vm.sh}
    ${pkgs.qemu_kvm}/bin/qemu-img convert -O qcow2 -c -o compression_type=zstd \
      -B ${previous} -F qcow2 $TMPDIR/work.qcow2 $out/disk.qcow2
  '';
  # GitHub's template, a layer a stage
  layers = lib.foldl' (done: n: done ++ [ (stage n (if done == [ ] then base else "${lib.last done}/disk.qcow2") payload) ])
    [ ] (lib.range 1 source.stages);
  github = "${lib.last layers}/disk.qcow2";

  # ours: the executor's guest side as a service of the image
  executor = pkgs.callPackage ../../package.nix { };
  engine = pkgs.callPackage ../../engine.nix { };
  wrkflw = pkgs.writeShellScript "wrkflw-runner"
    ''exec /usr/local/libexec/commonty-engine-as-runner ${lib.getExe engine} "$@"'';
  guest = {
    engine = "${wrkflw}";
    git = lib.getExe pkgs.git;
    path = lib.makeBinPath [ executor engine pkgs.git ];
    exporter = lib.getExe executor;
    artifacts = "/var/lib/commonty-ci/artifacts";
  };
  closure = pkgs.closureInfo { rootPaths = [ executor engine pkgs.git wrkflw ]; };
  # the guest reads its job through fw_cfg; Ubuntu ships that driver in
  # linux-modules-extra, for the kernel GitHub's build left in the image
  fwCfg = pkgs.runCommand "ubuntu-full-qemu-fw-cfg" { nativeBuildInputs = [ pkgs.dpkg ]; } ''
    dpkg-deb --fsys-tarfile ${ubuntuFetch {
      url = "https://snapshot.ubuntu.com/ubuntu/20261208T000000Z/pool/main/l/linux/linux-modules-extra-${source.kernel}_6.8.0-147.147_amd64.deb";
      hash = "sha256-s/FtFrVHlkl4hLJ4ELCUIkO9xu8m2hzoIelI7OOalJI=";
    }} | tar -x --wildcards '*/qemu_fw_cfg.ko*'
    mkdir $out
    cp lib/modules/${source.kernel}/kernel/drivers/firmware/qemu_fw_cfg.ko* $out/
  '';
  ours = pkgs.runCommand "ubuntu-full-payload-commonty" { } ''
    cp -r ${payload} $out
    chmod -R u+w $out
    install -m644 ${./commonty.sh} $out/commonty.sh
    mkdir $out/modules && cp ${fwCfg}/* $out/modules/
    echo ${source.kernel} > $out/kernel
    # this stage's plan is ours alone (sourced by run.sh)
    echo 'bash $P/commonty.sh || finish 1' > $out/plan.sh
    install -m755 ${./engine-as-runner} $out/engine-as-runner
    cp ${pkgs.writeText "guest.json" (builtins.toJSON guest)} $out/guest.json
  '';
  # the closure is too big for the payload (unpacked in /run): the last
  # stage takes it from the replay server instead, the one thing it serves
  served = pkgs.runCommand "ubuntu-full-closure-served" { } ''
    mkdir -p $out/blobs
    sed 's|^/||' ${closure}/store-paths > paths
    tar -cf closure.tar -C / --owner=0 --group=0 --numeric-owner -T paths
    sha=$(sha256sum closure.tar | cut -d' ' -f1)
    mv closure.tar $out/blobs/$sha
    printf '{"GET http://closure.image-build.commonty.org/closure.tar": [{"status": 200, "reason": "OK", "headers": [], "body": "%s"}]}' $sha > $out/index.json
  '';
  last = stage (source.stages + 1) github ours;
  image = pkgs.runCommand "commonty-ci-ubuntu-full" { } ''
    mkdir -p $out
    ln -s ${last}/disk.qcow2 $out/ubuntu-full.qcow2
    ln -s ${last}/results $out/results
  '';
  # The test alone may start from GitHub's finished disk as published: the
  # stages before ours, flattened, in parts, each held to its hash in
  # stored.json (stored.sh). It stands for the recipe only while GitHub's last
  # stage is the very derivation it was made from, so any change to the
  # recipe, the lock, the replay or what builds them is built from the recipe
  # again. What a box builds (`image`) never reads it.
  recipe = builtins.unsafeDiscardStringContext (lib.last layers).drvPath;
  fresh = storedPin != null && storedPin.recipe == recipe;
  storedDisk = pkgs.runCommand "ubuntu-full-github-stored" { } ''
    mkdir $out
    cat ${lib.concatMapStringsSep " " (p: pkgs.fetchurl { inherit (p) url hash; }) storedPin.parts} > $out/disk.qcow2
    echo "${storedPin.sha256}  $out/disk.qcow2" | sha256sum -c -
  '';
  # ours over the stored disk: it asks for the closure alone, so nothing of
  # the recording is downloaded
  lastStored = stageWith "${served}/blobs" (source.stages + 1) "${storedDisk}/disk.qcow2" ours;
  testImage =
    # said, not silent: the test is then an hour longer
    lib.warnIf (storedPin != null && !fresh)
      "ubuntu-full: stored.json is another recipe's; every stage is built (stored.sh make)"
      (if fresh then
      pkgs.runCommand "commonty-ci-ubuntu-full-test" { } ''
        mkdir -p $out
        ln -s ${lastStored}/disk.qcow2 $out/ubuntu-full.qcow2
        ln -s ${lastStored}/results $out/results
      ''
    else
      image);
  # replay.py and lock.py, offline (replay-test.sh)
  replayTest = pkgs.runCommand "ubuntu-full-replay-test" { nativeBuildInputs = [ pkgs.zstd pkgs.gnutar ]; } ''
    PYTHON=${python}/bin/python3 REPLAY=${./replay.py} LOCK=${./lock.py} CURL=${lib.getExe pkgs.curl} \
      bash ${./replay-test.sh} > $out
  '';
in
# Cloud Hypervisor opens ten files beneath a job's disk: the base, a layer a
# stage and ours are this many (core/ci/executor, backing_chain)
assert source.stages + 2 <= 10;
{
  inherit record seed payload base python image layers replayTest;
  inherit testImage recipe;
  github = lib.last layers;
}
