#!/usr/bin/env bash
# A Windows job run one level down, on the machine itself: the disks
# ci-vm-windows-disks kept (the fixture's test keys only), booted in the
# machine the executor gives Windows jobs (vm.rs, launch_windows: Secure
# Boot, a TPM of its own, the four NVMe disks), then its output disk read
# and checked as the executor and `commonty-ci-fixture verify` would.
# Inside the test VM QEMU's AHCI crashes once nested Windows resets its
# port (docs/design/ci.md, Windows), so this is the Windows guest's test.
#   windows-one-level.sh <image.qcow2> <disks dir> <work dir>
# Environment (tests/default.nix, ci-windows-one-level): QEMU_DIR
# OVMF_CODE OVMF_VARS SWTPM FIXTURE
set -euo pipefail
image=$1 disks=$2 work=$3
mkdir -p "$work"
"$QEMU_DIR/qemu-img" create -q -f qcow2 -F qcow2 -b "$(realpath "$image")" "$work/root.qcow2"
cp "$disks/request.disk" "$disks/source.raw" "$work/"
# the output disk as the executor makes it: its first sector, then empty
cp "$disks/output.head" "$work/output.raw"
chmod u+w "$work"/*.disk "$work"/*.raw
truncate -s "$(cat "$disks/output.size")" "$work/output.raw"
cp "$OVMF_VARS" "$work/vars.fd"
chmod u+w "$work/vars.fd"
cp -r "$disks/owner" "$work/owner"
chmod -R u+w "$work/owner"
mkdir -p "$work/tpm"
"$SWTPM" socket --tpm2 --tpmstate "dir=$work/tpm" --ctrl "type=unixio,path=$work/tpm.sock" --flags startup-clear &
swtpm=$!
trap 'kill $swtpm 2>/dev/null || true' EXIT
for _ in $(seq 100); do [ -S "$work/tpm.sock" ] && break; sleep 0.1; done
timeout "${TIMEOUT:-1800}" "$QEMU_DIR/qemu-system-x86_64" -no-user-config -nodefaults -display none -no-reboot \
  -monitor "unix:$work/monitor,server,nowait" -device VGA \
  -machine q35,smm=on,accel=kvm -cpu host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi -global driver=cfi.pflash01,property=secure,value=on \
  -smp 2 -m 3328M \
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE" \
  -drive "if=pflash,format=raw,unit=1,file=$work/vars.fd" \
  -chardev "socket,id=tpm,path=$work/tpm.sock" -tpmdev emulator,id=tpm0,chardev=tpm -device tpm-crb,tpmdev=tpm0 \
  -drive "if=none,id=root,file=$work/root.qcow2,format=qcow2" -device nvme,serial=root,drive=root,bootindex=0 \
  -drive "if=none,id=request,file=$work/request.disk,format=raw" -device nvme,serial=request,drive=request \
  -drive "if=none,id=source,file=$work/source.raw,format=raw" -device nvme,serial=source,drive=source \
  -drive "if=none,id=output,file=$work/output.raw,format=raw" -device nvme,serial=output,drive=output \
  -nic none </dev/null
"$FIXTURE" read-output "$work/owner" "$work/output.raw"
