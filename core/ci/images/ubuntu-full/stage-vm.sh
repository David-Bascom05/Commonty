#!/usr/bin/env bash
# One stage of the full Ubuntu image: boots the disk so far (a qcow2 over
# BASE) with the stage's payload (the disk on SCSI, as Azure's are: GitHub's
# tests look for sd* devices), lets run.sh provision it (systemd up, as
# on Packer's VM), and keeps what the stage wrote. The VM's only network is
# replay.py: recording from the real hosts (record) or answering from the
# lock (replay, inside the Nix build). Environment:
#   MODE record|replay   STAGE n   BASE disk   WORK the new overlay
#   PAYLOAD dir   SEED cloud-init seed   SIZE virtual size (first stage)
#   MEM MiB   CPUS   TIME guest clock (epoch; replay)
#   RECORD dir (record) | INDEX file, BLOBS dirs (replay)
#   RESULTS dir for the stage's results   REPLAY replay.py   PYTHON
#   SOCAT   QEMU_DIR (qemu-system-x86_64, qemu-img)
set -euo pipefail
tmp=$(mktemp -d)
trap 'kill $replay 2>/dev/null || true; rm -rf "$tmp"' EXIT

"$QEMU_DIR/qemu-img" create -q -f qcow2 -F qcow2 -b "$BASE" "$WORK" ${SIZE:-}

# the payload: the stage's files, its number and the CA made for it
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

echo "$STAGE" > "$tmp/stage"
tar -cf "$tmp/payload.tar" -C "$PAYLOAD" .
tar -rf "$tmp/payload.tar" -C "$tmp" ca.crt stage
truncate -s 1M "$tmp/status"
truncate -s 1G "$tmp/results"
truncate -s 8G "$tmp/swap"

rtc=()
[ -n "${TIME:-}" ] && rtc=(-rtc "base=$(date -u -d "@${TIME%.*}" +%Y-%m-%dT%H:%M:%S),clock=host")
fwd="guestfwd=tcp:10.0.2.100:443-cmd:$SOCAT - TCP:127.0.0.1:$port_https"
fwd="$fwd,guestfwd=tcp:10.0.2.100:80-cmd:$SOCAT - TCP:127.0.0.1:$port_http"
"$QEMU_DIR/qemu-system-x86_64" -machine q35,accel=kvm -cpu host -smp "${CPUS:-4}" -m "${MEM:-4608}" \
  -nodefaults -display none -no-reboot -serial stdio "${rtc[@]}" \
  -drive "if=none,id=root,file=$WORK,format=qcow2,discard=unmap,detect-zeroes=unmap,cache=unsafe" -device virtio-scsi-pci,id=scsi -device scsi-hd,drive=root,bootindex=0 \
  -drive "if=none,id=payload,file=$tmp/payload.tar,format=raw,readonly=on" -device virtio-blk-pci,drive=payload,serial=commonty-payload \
  -drive "if=none,id=status,file=$tmp/status,format=raw" -device virtio-blk-pci,drive=status,serial=commonty-status \
  -drive "if=none,id=results,file=$tmp/results,format=raw" -device virtio-blk-pci,drive=results,serial=commonty-results \
  -drive "if=none,id=swap,file=$tmp/swap,format=raw,cache=unsafe" -device virtio-blk-pci,drive=swap,serial=commonty-swap \
  -drive "if=none,id=seed,file=$SEED,format=raw,readonly=on" -device virtio-blk-pci,drive=seed \
  -netdev "user,id=n0,ipv6=off,$fwd" -device virtio-net-pci,netdev=n0 \
  -object rng-random,id=rng0,filename=/dev/urandom -device virtio-rng-pci,rng=rng0 </dev/null \
  | tr -d '\r' | tee "$tmp/console"
mkdir -p "$RESULTS"
cp "$tmp/console" "$RESULTS/console.log"

status=$(head -c 64 "$tmp/status" | tr -d '\0')
tar -xf "$tmp/results" -C "$RESULTS" 2>/dev/null || true
if [ "$MODE" = replay ] && [ -s "$tmp/misses" ]; then
  cp "$tmp/misses" "$RESULTS/misses.txt"
  echo "stage $STAGE: $(wc -l < "$tmp/misses") requests were not recorded:"
  head -50 "$tmp/misses"
fi
case $status in
  "COMMONTY-STATUS 0") echo "stage $STAGE: done" ;;
  *) echo "stage $STAGE: failed (${status:-no status})"; exit 1 ;;
esac
