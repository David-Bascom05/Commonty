# usage: commonty-data-pools-release <pool>...
# Each data pool that is not whole (its kstat state), unmounted lazily: the
# mount goes from the tree now and nothing waits on the disk behind it.
for pool in "$@"; do
  state=$(cat "/proc/spl/kstat/zfs/$pool/state" 2>/dev/null || echo gone)
  case "$state" in
    ONLINE | DEGRADED) ;;
    *)
      if mountpoint -q "/disks/$pool"; then
        echo "$pool is $state: letting go of /disks/$pool without waiting on its disk"
        umount -l "/disks/$pool" || true
      fi
      ;;
  esac
done
