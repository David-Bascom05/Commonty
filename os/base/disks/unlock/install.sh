# Run once by `commonty install`, inside the new system, with its pools open
# under the installer's throwaway keys: give them the box's own. Until the box
# enrols at its first boot, the key is in the TPM under no condition, and
# whoever has the whole machine can open it.
#
# From the wrapper: BOX, RECOVERY (an age recipient), POOLS.
read -r -a pools <<<"$POOLS"
dir=/boot/commonty/unlock
mkdir -p "$dir" /run/commonty
# a box installed before must not keep that install's files
rm -f "$dir"/{half,sig}.{pub,priv} "$dir"/recovery*.age "$dir"/left-* "$dir"/enrolled

key=$(random_hex)
install_key_store "$key"
printf '%s\n' "$key" | age -r "$RECOVERY" -o "$dir/recovery.age"
for pool in "${pools[@]}"; do
  write_pool_key "$key" "$pool" "/run/commonty/$pool.new"
  zfs change-key -o keyformat=raw -o "keylocation=file:///run/commonty/$pool.new" "$pool/enc"
  zfs set "keylocation=file:///run/commonty/$pool.key" "$pool/enc"
  rm -f "/run/commonty/$pool.new"
done
sync
say "the pools have this box's key; its recovery copy is $dir/recovery.age"
