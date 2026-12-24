#!/usr/bin/env bash
# The Windows runner image, built on the box that will run it
# (docs/design/ci.md, Windows): Microsoft's own installation media, set up
# unattended (autounattend.xml) in the machine the executor gives Windows
# jobs (UEFI with Secure Boot, a TPM, AHCI disks), then made a runner
# guest (provision.ps1). The edition and licence are the box's own: its OEM
# key from the firmware (the ACPI MSDM table), used on this box only,
# activated the normal way. The key goes only into the answer file on a
# disk in memory; it is never printed, logged or kept in the Nix store,
# and provision.ps1 clears it from Windows once activated. KEY=none builds
# from Microsoft's evaluation media, for our own tests only.
# Environment:
#   ISO  OVMF_CODE  OVMF_VARS  SWTPM  QEMU_DIR  MTOOLS  MKFS_VFAT  SOCAT
#   PAYLOAD (provision.ps1, boot.ps1, guest.json, bin/, git-installer.exe)
#   UNATTEND  KEY msdm|none  EDITION (KEY=none: the image's name)
#   STAGES (a base for the full image, core/ci/images/windows-full: the
#     build's own random key, 64 hex digits; its boots run only a stage
#     disk whose manifest carries this key's MAC: stage.ps1)
#   OUT (disk.qcow2, status.txt)  MEMORY  CPUS  DISK  SECRET_DIR (in memory)
set -euo pipefail
# the executor's Windows CPU (core/ci/executor/src/vm.rs, WINDOWS_CPU): no
# VMX/SVM, so no VBS hypervisor in Windows, and Hyper-V's enlightenments
WINDOWS_CPU=host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi
umask 077
secret=$(mktemp -d "${SECRET_DIR:-/run}/commonty-windows.XXXXXX")
tpm=$(mktemp -d)
trap 'kill $swtpm 2>/dev/null || true; rm -rf "$secret" "$tpm"' EXIT
mkdir -p "$OUT"

# the answer file, in memory only
password=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
if [ "$KEY" = msdm ]; then
  msdm=/sys/firmware/acpi/tables/MSDM
  [ -r "$msdm" ] || { echo "no OEM key in this box's firmware: no Windows"; exit 3; }
  # the key: 29 characters at offset 56 (Microsoft's MSDM layout)
  key=$(dd if="$msdm" bs=1 skip=56 count=29 status=none)
  printf %s "$key" > "$secret/key"
  [[ $key =~ ^[A-Z0-9]{5}(-[A-Z0-9]{5}){4}$ ]] || { echo "the firmware's OEM key does not read"; exit 3; }
  selection=""
  product="<ProductKey><Key>$key</Key><WillShowUI>Never</WillShowUI></ProductKey>"
  unset key
elif [[ $KEY == dummy:* ]]; then
  # tests: a key everyone knows (Microsoft's published generic key for the
  # edition), through every step a real one takes, the search included
  key=${KEY#dummy:}
  printf %s "$key" > "$secret/key"
  selection="<InstallFrom><MetaData wcm:action=\"add\"><Key>/IMAGE/NAME</Key><Value>$EDITION</Value></MetaData></InstallFrom>"
  product="<ProductKey><Key>$key</Key><WillShowUI>Never</WillShowUI></ProductKey>"
  unset key
else
  selection="<InstallFrom><MetaData wcm:action=\"add\"><Key>/IMAGE/NAME</Key><Value>$EDITION</Value></MetaData></InstallFrom>"
  product=""
fi
answer="$secret/autounattend.xml"
python3 - "$UNATTEND" "$answer" <<EOF
import sys
s = open(sys.argv[1]).read()
s = s.replace("@IMAGE_SELECTION@", """$selection""").replace("@PRODUCT_KEY@", """$product""").replace("@PASSWORD@", "$password")
open(sys.argv[2], "w").write(s)
EOF
unset product password

# the payload disk: the answer file, provision.ps1 and what it installs;
# provision.ps1 writes its status back on it
fat="$secret/payload.img"
"$MKFS_VFAT" -n COMMONTY -C "$fat" $((512 * 1024)) >/dev/null
"$MTOOLS/mcopy" -s -i "$fat" "$answer" "$PAYLOAD"/* ::
[ "$KEY" = msdm ] && "$MTOOLS/mcopy" -i "$fat" /dev/null ::activate
# a base for GitHub's tool set (core/ci/images/windows-full): its stages run at boot
if [ -n "${STAGES:-}" ]; then
  [[ $STAGES =~ ^[0-9a-f]{64}$ ]] || { echo "STAGES: the build's stage key, 64 hex digits"; exit 3; }
  printf %s "$STAGES" > "$secret/stages"
  "$MTOOLS/mcopy" -i "$fat" "$secret/stages" ::stages
fi
rm -f "$answer"

"$QEMU_DIR/qemu-img" create -q -f qcow2 "$OUT/disk.qcow2" "${DISK:-128G}"
cp "$OVMF_VARS" "$OUT/vars.fd"
chmod u+w "$OUT/vars.fd"
"$SWTPM" socket --tpm2 --tpmstate "dir=$tpm" --ctrl "type=unixio,path=$tpm/sock" --flags startup-clear &
swtpm=$!
for _ in $(seq 100); do [ -S "$tpm/sock" ] && break; sleep 0.1; done

# "Press any key to boot from CD or DVD" (Microsoft's ISOs as published):
# pressed, for the first seconds
[ -n "${PRESS_KEY:-}" ] && (for _ in $(seq 20); do sleep 1; echo "sendkey ret" | "$SOCAT" - "UNIX-CONNECT:$tpm/monitor" >/dev/null 2>&1 || true; done) &
# Setup restarts the machine several times: the disk boots first once it
# has Windows, the media until then; the machine ends when Windows powers off
timeout "${TIMEOUT:-10800}" "$QEMU_DIR/qemu-system-x86_64" -machine q35,smm=on,accel=kvm -cpu "$WINDOWS_CPU" \
  -smp "${CPUS:-2}" -m "${MEMORY:-4096}" -nodefaults -display none \
  -monitor "unix:$tpm/monitor,server,nowait" -device VGA \
  -global driver=cfi.pflash01,property=secure,value=on \
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE" \
  -drive "if=pflash,format=raw,unit=1,file=$OUT/vars.fd" \
  -chardev "socket,id=tpm,path=$tpm/sock" -tpmdev emulator,id=tpm0,chardev=tpm -device tpm-crb,tpmdev=tpm0 \
  -device ahci,id=ahci \
  -drive "if=none,id=root,file=$OUT/disk.qcow2,format=qcow2,discard=unmap" -device nvme,serial=root,drive=root,bootindex=0 \
  -drive "if=none,id=cd,file=$ISO,format=raw,media=cdrom,readonly=on" -device ide-cd,bus=ahci.1,drive=cd,bootindex=1 \
  -device qemu-xhci -drive "if=none,id=payload,file=$fat,format=raw" -device usb-storage,drive=payload,removable=on \
  -nic user,model=e1000e,ipv6=off </dev/null

"$MTOOLS/mcopy" -n -i "$fat" ::status.txt "$OUT/status.txt" 2>/dev/null || echo "no status" > "$OUT/status.txt"
"$MTOOLS/mcopy" -n -i "$fat" ::commonty-provision.log "$OUT/provision.log" 2>/dev/null || true
cat "$OUT/status.txt"
# not ok: provision.ps1's log says why, once it is known to hold no key
if ! head -1 "$OUT/status.txt" | grep -qx ok; then
  if [ ! -f "$OUT/provision.log" ]; then
    echo "no provision.log"
  elif [ -s "$secret/key" ] && ! python3 -c 'import sys, tarfile; t = tarfile.open(fileobj=sys.stdout.buffer, mode="w|"); t.add(sys.argv[1], "provision.log"); t.close()' "$OUT/provision.log" \
      | python3 "$SCAN" "$secret/key"; then
    echo "provision.log not shown"
  else
    cat "$OUT/provision.log"
  fi
  exit 1
fi
# the key must be nowhere in the image, registry hives included (only the
# page and hibernation files are left out: no one but an administrator
# reads them, and provision.ps1 clears the page file at every shutdown)
if [ -s "$secret/key" ]; then
  if ! "$GUESTFISH" --ro -a "$OUT/disk.qcow2" -i tar-out / - excludes:"pagefile.sys hiberfil.sys swapfile.sys" \
      | python3 "$SCAN" "$secret/key"; then
    echo "the image could not be searched, or holds the product key: not used"
    mv "$OUT/disk.qcow2" "$OUT/disk.qcow2.leaked"
    exit 4
  fi
  echo "the product key is nowhere in the image"
fi
