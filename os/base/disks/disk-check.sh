# every dataset of every pool named is the pool's own root, unmounted, or is
# under <pool>/enc and encrypted
bad=0
for pool in "$@"; do
  # a data disk that failed or is gone is the report's to say (os/base/alerts)
  if ! zpool list "$pool" >/dev/null 2>&1; then
    echo "$pool is not here"
    continue
  fi
  list=$(zfs list -H -r -o name,encryption,mountpoint "$pool")
  while IFS=$'\t' read -r name encryption mountpoint; do
    case $name in
      "$pool")
        if [ "$mountpoint" != none ]; then
          echo "$name is mounted outside the encrypted root"
          bad=1
        fi
        ;;
      "$pool/enc" | "$pool/enc/"*)
        if [ "$encryption" = off ]; then
          echo "$name is not encrypted"
          bad=1
        fi
        ;;
      *)
        echo "$name is outside $pool/enc"
        bad=1
        ;;
    esac
  done <<<"$list"
done
exit "$bad"
