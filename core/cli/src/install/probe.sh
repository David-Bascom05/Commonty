# what a machine is, one "key value" a line, for core/cli/src/install/machine.rs
set -eu
efi() {
  f=/sys/firmware/efi/efivars/$1-8be4df61-93ca-11d2-aa0d-00e098032b8c
  [ -r "$f" ] && od -An -tu1 -j4 -N1 "$f" | tr -d ' ' || true
}
echo "arch $(uname -m)"
[ -d /sys/firmware/efi ] && echo "uefi 1"
echo "setup-mode $(efi SetupMode)"
echo "tpm $(cat /sys/class/tpm/tpm0/tpm_version_major 2>/dev/null || true)"
# the kinds of boot measurement the TPM is keeping
for bank in sha256 sha1; do
  if [ -e "/sys/class/tpm/tpm0/pcr-$bank/7" ]; then echo "pcr $bank"; fi
done
echo "threads $(nproc)"
# what the installer found out about newer firmware (os/installer/firmware.nix)
if [ -r /run/commonty-firmware.issue ]; then head -n1 /run/commonty-firmware.issue; fi
awk '/^MemTotal:/ {print "memory " $2 * 1024}' /proc/meminfo

# the module a device's driver is in; a driver built into the kernel has none
driver() {
  [ -e "$1/driver/module" ] || return 0
  m=$(readlink -f "$1/driver/module")
  # a built-in driver (pcieportdrv) can have /sys/module/<name> too; only a
  # loadable one has initstate
  [ -e "$m/initstate" ] || return 0
  basename "$m"
}
for n in /sys/class/net/*; do
  [ -e "$n/device" ] || continue
  [ -e "$n/wireless" ] && continue
  echo "wired $(basename "$n")"
  m=$(driver "$n/device")
  [ -z "$m" ] || echo "module $m"
done
# the drivers behind every disk, up to the bus it hangs from
for b in /sys/block/*; do
  [ -e "$b/device" ] || continue
  d=$(readlink -f "$b/device")
  while [ "$d" != /sys/devices ] && [ "$d" != / ]; do
    m=$(driver "$d")
    [ -z "$m" ] || echo "module $m"
    d=$(dirname "$d")
  done
done

# an AMD GPU's driver, wherever there is one: on AMD's processors with one
# built in, the firmware TPM corrupts a core until the GPU has been brought up,
# so the early boot brings it up before it opens the disks
# (os/base/system/tpm.nix)
for p in /sys/bus/pci/devices/*; do
  case "$(cat "$p/class" 2>/dev/null)" in 0x03*) ;; *) continue ;; esac
  [ "$(cat "$p/vendor" 2>/dev/null)" = 0x1002 ] && echo "module amdgpu" && break
done

# disks: a stable name, the size, whether it is in use, and what it calls itself
for b in /sys/block/*; do
  name=$(basename "$b")
  [ -e "$b/device" ] || continue
  [ "$(cat "$b/ro")" = 0 ] || continue
  [ "$(cat "$b/size")" != 0 ] || continue
  id=
  for link in /dev/disk/by-id/*; do
    [ "$(readlink -f "$link")" = "/dev/$name" ] || continue
    case $(basename "$link") in
      wwn-* | nvme-eui.*) [ -n "$id" ] || id=$link ;;
      *) id=$link && break ;;
    esac
  done
  [ -n "$id" ] || continue
  used=0
  if lsblk -nro MOUNTPOINTS "/dev/$name" | grep -q .; then used=1; fi
  model=$(lsblk -dnro MODEL "/dev/$name" | head -n1)
  echo "disk $id $(($(cat "$b/size") * 512)) $used $model"
  holds=$(lsblk -nro FSTYPE "/dev/$name" | sort -u | tr '\n' ' ' | sed 's/^ *//')
  if [ -n "$holds" ]; then echo "holds $id $holds"; fi
done
