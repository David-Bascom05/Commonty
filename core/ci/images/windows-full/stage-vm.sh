#!/usr/bin/env bash
# One stage of the full Windows image: boots the disk so far (a qcow2 over
# BASE, with the firmware variables the stage before left) in the machine
# the executor gives Windows jobs (UEFI with Secure Boot, a TPM, AHCI,
# e1000e), lets run.ps1 provision it from the stage disk (label CMTSTAGE),
# and keeps what the stage wrote. The VM's only network is replay.py:
# recording from the real hosts (record) or answering from the lock
# (replay). Environment:
#   MODE record|replay   STAGE n   BASE disk   VARS firmware variables in
#   WORK the new overlay   WORK_VARS firmware variables out
#   PAYLOAD dir   MEM MiB   CPUS   TIME guest clock (epoch; replay)
#   RECORD dir (record) | INDEX file, BLOBS dirs (replay)
#   RESULTS dir   REPLAY replay.py   PYTHON   SOCAT   QEMU_DIR
#   OVMF_CODE   SWTPM   MTOOLS   MKFS_VFAT   TIMEOUT seconds
#   STAGE_KEY file: the build's stage key (hex), as the base was given it
set -euo pipefail
# the executor's Windows CPU (core/ci/executor/src/vm.rs, WINDOWS_CPU): no
# VMX/SVM, so no VBS hypervisor in Windows, and Hyper-V's enlightenments
WINDOWS_CPU=host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi
tmp=$(mktemp -d)
trap 'kill $replay $swtpm ${tailer:-} 2>/dev/null || true; rm -rf "$tmp"' EXIT

# GitHub's runner disk, 256 GiB (the base installs to 128); run.ps1 grows C:
"$QEMU_DIR/qemu-img" create -q -f qcow2 -F qcow2 -b "$BASE" "$WORK" 256G
cp "$VARS" "$WORK_VARS"
chmod u+w "$WORK_VARS"

port_https=$((20000 + RANDOM % 20000)); port_http=$((port_https + 1))
args=(--ca "$tmp/ca.crt" --ready "$tmp/ready" --https "127.0.0.1:$port_https" --http "127.0.0.1:$port_http")
[ -n "${TIME:-}" ] && args+=(--time "$TIME")
if [ "$MODE" = record ]; then
  mkdir -p "$RECORD"
  "$PYTHON" "$REPLAY" record "$RECORD" "${args[@]}" 2>>"$RECORD/replay.log" &
else
  blobs=()
  for b in $BLOBS; do blobs+=(--blobs "$b"); done
  "$PYTHON" "$REPLAY" replay "$INDEX" "${blobs[@]}" --misses "$tmp/misses" "${args[@]}" &
fi
replay=$!
for _ in $(seq 100); do [ -e "$tmp/ready" ] && break; sleep 0.2; done
[ -e "$tmp/ready" ] || { echo "replay server did not start"; exit 1; }

# the stage disk: the stage's files, its number and the CA made for it,
# every one in the manifest, which carries the build key's MAC (the base's
# stage.ps1 runs nothing else); run.ps1 writes its status, log and results
# back on it
mkdir "$tmp/disk"
cp -r "$PAYLOAD"/. "$tmp/disk/"
chmod -R u+w "$tmp/disk"
echo "$STAGE" > "$tmp/disk/stage"
cp "$tmp/ca.crt" "$tmp/disk/ca.crt"
(cd "$tmp/disk" && find . -type f -printf '%P\n' | LC_ALL=C sort | xargs -d '\n' sha256sum) > "$tmp/manifest.sha256"
"$PYTHON" -c 'import hmac, hashlib, sys; k = bytes.fromhex(open(sys.argv[1]).read().strip()); print(hmac.new(k, open(sys.argv[2], "rb").read(), hashlib.sha256).hexdigest())' \
  "$STAGE_KEY" "$tmp/manifest.sha256" > "$tmp/disk/manifest.mac"
mv "$tmp/manifest.sha256" "$tmp/disk/manifest.sha256"
"$MKFS_VFAT" -F 32 -n CMTSTAGE -C "$tmp/stage.img" $((1024 * 1024)) >/dev/null
"$MTOOLS/mcopy" -s -i "$tmp/stage.img" "$tmp/disk"/* ::

"$SWTPM" socket --tpm2 --tpmstate "dir=$tmp" --ctrl "type=unixio,path=$tmp/tpm.sock" --flags startup-clear &
swtpm=$!
for _ in $(seq 100); do [ -S "$tmp/tpm.sock" ] && break; sleep 0.1; done

# run.ps1's lines as they come (the first serial port)
touch "$tmp/serial.log"
tail -f "$tmp/serial.log" &
tailer=$!
rtc=()
[ -n "${TIME:-}" ] && rtc=(-rtc "base=$(date -u -d "@${TIME%.*}" +%Y-%m-%dT%H:%M:%S),clock=host")
fwd="guestfwd=tcp:10.0.2.100:443-cmd:$SOCAT - TCP:127.0.0.1:$port_https"
fwd="$fwd,guestfwd=tcp:10.0.2.100:80-cmd:$SOCAT - TCP:127.0.0.1:$port_http"
timeout "${TIMEOUT:-28800}" "$QEMU_DIR/qemu-system-x86_64" -machine q35,smm=on,accel=kvm -cpu "$WINDOWS_CPU" \
  -smp "${CPUS:-4}" -m "${MEM:-6144}" -nodefaults -display none -no-reboot "${rtc[@]}" \
  -monitor "unix:$tmp/monitor,server,nowait" -device VGA -serial "file:$tmp/serial.log" \
  -global driver=cfi.pflash01,property=secure,value=on \
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE" \
  -drive "if=pflash,format=raw,unit=1,file=$WORK_VARS" \
  -chardev "socket,id=tpm,path=$tmp/tpm.sock" -tpmdev emulator,id=tpm0,chardev=tpm -device tpm-crb,tpmdev=tpm0 \
  -drive "if=none,id=root,file=$WORK,format=qcow2,discard=unmap,detect-zeroes=unmap,cache=unsafe" -device nvme,serial=root,drive=root,bootindex=0 \
  -device qemu-xhci -drive "if=none,id=stage,file=$tmp/stage.img,format=raw" -device usb-storage,drive=stage,removable=on \
  -netdev "user,id=n0,ipv6=off,$fwd" -device e1000e,netdev=n0 \
  -object rng-random,id=rng0,filename=/dev/urandom -device virtio-rng-pci,rng=rng0 </dev/null || true

mkdir -p "$RESULTS"
"$MTOOLS/mcopy" -n -i "$tmp/stage.img" ::stage.log "$RESULTS/stage.log" 2>/dev/null || true
"$MTOOLS/mcopy" -n -s -i "$tmp/stage.img" ::results "$RESULTS/" 2>/dev/null || true
status=$("$MTOOLS/mtype" -i "$tmp/stage.img" ::status.txt 2>/dev/null | tr -d '\r\n' || true)
if [ "$MODE" = replay ] && [ -s "$tmp/misses" ]; then
  cp "$tmp/misses" "$RESULTS/misses.txt"
  echo "stage $STAGE: $(wc -l < "$tmp/misses") requests were not recorded:"
  head -50 "$tmp/misses"
fi
tail -40 "$RESULTS/stage.log" 2>/dev/null || true
case $status in
  "COMMONTY-STATUS 0") echo "stage $STAGE: done" ;;
  *) echo "stage $STAGE: failed (${status:-no status})"; exit 1 ;;
esac
