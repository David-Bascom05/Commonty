# GitHub's Windows tool set on the box's own Windows image, rebuilt without
# the internet as ubuntu-full is: its network is a lock (record, then
# replay.py answering from it). The base is the box's own install
# (core/ci/images/windows, STAGES=1), so the stages run on the box, as root,
# outside the Nix store, as that build does; everything they are given
# comes from here. Two plans share this recipe:
#   lean (core/ci/images/windows-lean, `windows-latest`, `windows-2025`):
#     what Commonty's own Windows jobs use;
#   full (this directory): runner-images' windows-2025 template and its
#     install scripts, unchanged but for compat.ps1 and the steps plan.ps1
#     leaves out; a later option, built on no box.
{ pkgs, lib, lean ? false }:
let
  name = if lean then "windows-lean" else "windows-full";
  here = if lean then ../windows-lean else ./.;
  source = lib.importJSON (here + "/source.json");
  # the recording's lock (ubuntu-full/lock.py --name <name>
  # --drop ./background.txt --immutable ./immutable.txt)
  lock = if builtins.pathExists (here + "/lock.json") then lib.importJSON (here + "/lock.json") else null;
  ubuntu = ../ubuntu-full;
  runnerImages = pkgs.fetchFromGitHub {
    owner = "actions";
    repo = "runner-images";
    inherit (source.runner_images) rev hash;
  };
  python = pkgs.python3.withPackages (ps: [ ps.cryptography ]);
  ovmf = pkgs.OVMFFull.fd;
  payload = pkgs.runCommand "${name}-payload" { } (if lean then ''
    mkdir $out
    cp ${./run.ps1} $out/run.ps1
    cp ${./dns.ps1} $out/dns.ps1
    cp ${here + "/plan.ps1"} $out/plan.ps1
    cp ${here + "/lean.ps1"} $out/lean.ps1
    cp ${here + "/check.ps1"} $out/check.ps1
  '' else ''
    mkdir -p $out/runner-images/helpers $out/runner-images/images
    cp -r ${runnerImages}/images/windows $out/runner-images/images/
    cp -r ${runnerImages}/helpers/software-report-base $out/runner-images/helpers/
    chmod -R u+w $out
    cp ${./run.ps1} $out/run.ps1
    cp ${./plan.ps1} $out/plan.ps1
    cp ${./dns.ps1} $out/dns.ps1
    cp ${./compat.ps1} $out/compat.ps1
    cp ${./features.ps1} $out/features.ps1
    cp ${./tests.ps1} $out/tests.ps1
    echo ${source.image_version} > $out/image-version
  '');
  common = ''
    export PAYLOAD=${payload} REPLAY=${ubuntu}/replay.py PYTHON=${python}/bin/python3
    export SOCAT=${lib.getExe pkgs.socat} QEMU_DIR=${pkgs.qemu_kvm}/bin
    export OVMF_CODE=${ovmf}/FV/OVMF_CODE.ms.fd SWTPM=${lib.getExe' pkgs.swtpm "swtpm"}
    export MTOOLS=${pkgs.mtools}/bin MKFS_VFAT=${pkgs.dosfstools}/bin/mkfs.vfat
    export SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
    export PATH=${lib.makeBinPath [ pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gnutar ]}:$PATH
  '';
  # record: GitHub's build once with the internet, every request kept, over
  # a base built from Microsoft's evaluation media (KEY=none, STAGES=the
  # key in <base dir>/stage.key); the requests do not depend on the licence
  #   record <dir> <base dir: disk.qcow2, vars.fd, stage.key> [from] [to]
  record = pkgs.writeShellScript "${name}-record" ''
    set -euo pipefail
    dir=$1; base=$2; from=''${3:-1}; to=''${4:-${toString source.stages}}
    ${common}
    export MODE=record MEM=''${MEM:-6144} CPUS=''${CPUS:-4}
    export STAGE_KEY=$base/stage.key
    for s in $(seq "$from" "$to"); do
      d=$dir/stage-$s
      [ -e "$d/disk.qcow2" ] && { echo "$d already recorded"; exit 1; }
      mkdir -p "$d"
      if [ "$s" = 1 ]; then b=$base/disk.qcow2; v=$base/vars.fd; else b=$dir/stage-$((s - 1))/disk.qcow2; v=$dir/stage-$((s - 1))/vars.fd; fi
      date +%s > "$d/time"
      STAGE=$s BASE=$b VARS=$v WORK=$d/disk.qcow2 WORK_VARS=$d/vars.fd RECORD=$d/record RESULTS=$d/results \
        bash ${./stage-vm.sh} 2>&1 | tee "$d/console.log"
    done
    if [ "$to" = ${toString source.stages} ]; then
      GUESTFISH=${pkgs.libguestfs-with-appliance}/bin/guestfish bash ${./check.sh} "$dir/stage-$to/disk.qcow2"
    fi
  '';
  # the lock's network, as ubuntu-full's: large bodies fetched again from
  # where they came, by SHA-256, the rest from the published bundle
  downloads = pkgs.runCommand "${name}-downloads" {
    passAsFile = [ "links" ];
    links = lib.concatMapStrings (f:
      let sha = builtins.elemAt f 0; in
      "${sha} ${pkgs.fetchurl { url = builtins.elemAt f 2; sha256 = sha; name = "${name}-${builtins.substring 0 12 sha}"; }}\n"
    ) lock.fetch;
  } ''
    mkdir $out
    while read -r sha path; do ln -s "$path" "$out/$sha"; done < "$linksPath"
  '';
  bundle = pkgs.runCommand "${name}-bundle" { nativeBuildInputs = [ pkgs.zstd ]; } ''
    mkdir $out
    zstd -dc ${pkgs.fetchurl { inherit (lock.bundle) url hash; name = "${name}-bundle.tar.zst"; }} | tar -x -C $out
  '';
  # build: on the box, as root, after its own base (core/ci/images/windows,
  # STAGES=<its stage key>), with no network but the lock; the finished
  # image checked from outside (check.sh)
  #   build <dir> <base dir: disk.qcow2, vars.fd, stage.key>
  build = pkgs.writeShellScript "${name}-build" ''
    set -euo pipefail
    dir=$1; base=$2
    ${common}
    export MODE=replay MEM=''${MEM:-6144} CPUS=''${CPUS:-4} STAGE_KEY=$base/stage.key
    export BLOBS="${bundle}/blobs ${downloads}"
    for s in $(seq 1 ${toString source.stages}); do
      d=$dir/stage-$s
      if [ "$s" = 1 ]; then b=$base/disk.qcow2; v=$base/vars.fd; else b=$dir/stage-$((s - 1))/disk.qcow2; v=$dir/stage-$((s - 1))/vars.fd; fi
      mkdir -p "$d"
      times='${builtins.toJSON (lock.time or { })}'
      STAGE=$s BASE=$b VARS=$v WORK=$d/disk.qcow2 WORK_VARS=$d/vars.fd RESULTS=$d/results \
        INDEX=${bundle}/index-$s.json TIME=$(${pkgs.jq}/bin/jq -r --arg s "$s" '.[$s]' <<<"$times") \
        bash ${./stage-vm.sh}
    done
    GUESTFISH=${pkgs.libguestfs-with-appliance}/bin/guestfish bash ${./check.sh} "$dir/stage-${toString source.stages}/disk.qcow2"
  '';
in
{
  inherit payload record;
  build = if lock == null then null else build;
  # the finished image read from outside: nothing of the stages is left
  check = pkgs.writeShellScript "${name}-check" ''
    GUESTFISH=${pkgs.libguestfs-with-appliance}/bin/guestfish exec bash ${./check.sh} "$@"
  '';
}
