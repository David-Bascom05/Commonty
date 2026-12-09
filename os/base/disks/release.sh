# usage: commonty-data-pools-release <pool>...
# Run as the box stops, when the mounts would go (every service is down by then).
# A data pool that lost its disk cannot be unmounted or synced: the kernel waits
# on the disk for ever, holds the mount's lock while it does, and every later
# sync waits behind it. So when one is broken, nothing touches it: everything
# else is synced on its own, the journal written, and the box goes down at once
# (ZFS needs no unmount: it is whole after any stop, as after a power cut).
broken=""
for pool in "$@"; do
  state=$(cat "/proc/spl/kstat/zfs/$pool/state" 2>/dev/null || echo gone)
  case "$state" in
    ONLINE | DEGRADED) ;;
    gone) ;;
    *) broken="$broken $pool" ;;
  esac
done
[ -n "$broken" ] || exit 0
echo "failed data pool(s)$broken: stopping without unmounting them"
journalctl --sync || true
# every other filesystem synced one by one: syncfs touches only its own
while read -r _ target _ _; do
  skip=""
  for pool in $broken; do
    case "$target" in "/disks/$pool" | "/disks/$pool/"*) skip=1 ;; esac
  done
  [ -n "$skip" ] || timeout 20 sync -f "$target" 2>/dev/null || true
done < <(awk '$3 ~ /^(zfs|vfat|ext4|xfs|btrfs)$/' /proc/self/mounts)
# straight to the kernel, without the global sync that would wait on the pool
if timeout 5 systemctl list-jobs --no-legend 2>/dev/null | grep -q 'reboot.target'; then
  reboot --force --no-sync
else
  poweroff --force --no-sync
fi
