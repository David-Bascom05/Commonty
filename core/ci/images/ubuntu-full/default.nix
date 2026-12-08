# The full Ubuntu image (`runs-on: ubuntu-latest`, `ubuntu-24.04`):
# GitHub's own build of ubuntu-24.04 (actions/runner-images, its Packer
# template and install scripts, unchanged) on Canonical's Ubuntu 24.04 cloud
# image, rebuilt without the internet. Its network is a lock: every request
# GitHub's scripts made when the lock was recorded (record.sh), answered
# with the same bytes (replay.py), each large file fetched again from where
# it came and checked by its SHA-256, the rest from one pinned, hashed
# bundle. The disk is a chain of qcow2 layers, one per stage of the
# template (plan.sh); the last one, ours, makes it a runner guest.
{ pkgs, lib, ... }:
let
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
          After=network-online.target cloud-final.service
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
  downloads = pkgs.runCommand "ubuntu-full-downloads" {
    passAsFile = [ "links" ];
    links = lib.concatMapStrings (f: "${builtins.elemAt f 0} ${pkgs.fetchurl {
      url = builtins.elemAt f 2;
      sha256 = builtins.elemAt f 0;
      name = "ubuntu-full-${builtins.substring 0 12 (builtins.elemAt f 0)}";
    }}\n") lock.fetch;
  } ''
    mkdir $out
    while read -r sha path; do ln -s "$path" "$out/$sha"; done < "$linksPath"
  '';
  bundle = pkgs.runCommand "ubuntu-full-bundle" { nativeBuildInputs = [ pkgs.zstd ]; } ''
    mkdir $out
    zstd -dc ${pkgs.fetchurl { inherit (lock.bundle) url hash; }} | tar -x -C $out
  '';

  # one stage: the disk so far, booted, provisioned, and what it wrote kept
  # as a compressed qcow2 over it
  stage = n: previous: payload': pkgs.runCommand "ubuntu-full-stage-${toString n}" {
    requiredSystemFeatures = [ "kvm" ];
    nativeBuildInputs = [ pkgs.gnutar pkgs.coreutils ];
  } ''
    ${common}
    export PAYLOAD=${payload'} MODE=replay STAGE=${toString n} BASE=${previous} WORK=$TMPDIR/work.qcow2
    export SIZE=${if n == 1 then source.disk else ""} MEM=4608 CPUS=$NIX_BUILD_CORES
    export INDEX=${bundle}/index-${toString n}.json BLOBS="${bundle}/blobs ${downloads}"
    export TIME=${toString (lock.time.${toString n} or 1765152000)} RESULTS=$out/results
    mkdir -p $out
    bash ${./stage-vm.sh}
    ${pkgs.qemu_kvm}/bin/qemu-img convert -O qcow2 -c -o compression_type=zstd \
      -B ${previous} -F qcow2 $TMPDIR/work.qcow2 $out/disk.qcow2
  '';
  github = lib.foldl' (previous: n: "${stage n previous payload}/disk.qcow2") base
    (lib.range 1 source.stages);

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
  ours = pkgs.runCommand "ubuntu-full-payload-commonty" { } ''
    cp -r ${payload} $out
    chmod -R u+w $out
    install -m644 ${./commonty.sh} $out/commonty.sh
    install -m755 ${./engine-as-runner} $out/engine-as-runner
    cp ${pkgs.writeText "guest.json" (builtins.toJSON guest)} $out/guest.json
    sed 's|^/||' ${closure}/store-paths > paths
    tar -cf $out/closure.tar -C / --owner=0 --group=0 --numeric-owner -T paths
  '';
  last = stage (source.stages + 1) github ours;
  image = pkgs.runCommand "commonty-ci-ubuntu-full" { } ''
    mkdir -p $out
    ln -s ${last}/disk.qcow2 $out/ubuntu-full.qcow2
    ln -s ${last}/results $out/results
  '';
in
{
  inherit record seed payload base python image;
}
