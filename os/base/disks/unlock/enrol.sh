# On the running box. While the install's key is still there: make the TPM's
# signing key and half under this signed boot, give the unlock service the
# other half, move the pools to the key the two make, and erase the install's.
# Safe to stop anywhere and run again. Afterwards: check in, so the service
# knows where home is and the box knows it can still unlock.
#
# From the wrapper: BOX, URL, RECOVERY, POOLS.
read -r -a pools <<<"$POOLS"
dir=/boot/commonty/unlock

# A data disk that was not there when the box enrolled is still under the key
# it had at the install. That pool key is kept in left-<pool>, under a pad only
# the box's two halves make, and the disk is moved once it is seen. Until then
# its recovery copy is the way in

# <pool>, loaded: under <new key file> from now on
move_pool() {
  zfs change-key -o keyformat=raw -o "keylocation=file://$2" "$1/enc" &&
    zfs set "keylocation=file:///run/commonty/$1.key" "$1/enc" &&
    rm -f "$2"
}

# <pool> <old pool key> <new pool key>
move_left() {
  local pool=$1 new=/run/commonty/$1.new
  mkdir -p /run/commonty
  hex_to_file "$3" "$new"
  if [ "$(zfs get -H -o value keystatus "$pool/enc")" != available ] &&
    ! zfs load-key -L "file://$new" "$pool/enc" 2>/dev/null; then
    hex_to_file "$2" "/run/commonty/$pool.old"
    zfs load-key -L "file:///run/commonty/$pool.old" "$pool/enc" || return 1
    rm -f "/run/commonty/$pool.old"
  fi
  move_pool "$pool" "$new"
}

# <box key> <pool>: what its old key is kept under
left_pad() { pool_key_hex "$1" "left-$2"; }

# the box's half from the TPM is in $half; the other is asked for only when a
# disk that was away is there
move_left_pools() {
  local file pool key='' old
  for file in "$dir"/left-*; do
    [ -e "$file" ] || continue
    pool=${file##*/left-}
    if ! zpool list "$pool" >/dev/null 2>&1; then
      say "$pool is still not here: its disk opens with $dir/recovery-$pool.age"
      continue
    fi
    if [ -z "$key" ] &&
      ! { [ "$(ask unlock unlock "$dir/sig")" = 200 ] && key=$(xor "$half" "$(cat "$work/answer")"); }; then
      say "$pool is here: waiting for the unlock service to move it to the box's key"
      return 0
    fi
    if old=$(xor "$(cat "$file")" "$(left_pad "$key" "$pool")") &&
      move_left "$pool" "$old" "$(pool_key_hex "$key" "$pool")"; then
      rm -f "$file" "$dir/recovery-$pool.age"
      sync
      systemctl start "disks-$pool.mount" || true
      say "$pool is here: now under the box's key"
    else
      say "$pool is here and could not be moved to the box's key: trying again later"
    fi
  done
}

if ! install_key_present; then
  # Could this box unlock if it restarted now: its TPM still opens its half
  # under the boot it runs (what it does with it goes nowhere), and the
  # service says it would give the other one. Why not is kept for the report
  note=/var/lib/commonty/unlock-check
  mkdir -p /var/lib/commonty
  why=
  if ! half=$(unseal "$dir/half" 2>/dev/null); then
    why="the TPM will not open this box's half under the boot it runs: a restart would not unlock"
  else
    PLACE=$(place_of "$half")
    status=$(ask unlock/checkin "unlock checkin" "$dir/sig")
    case $status in
      200) ;;
      404) why="the unlock service keeps no half for this box: a restart would not unlock" ;;
      403)
        if grep -q stolen "$work/answer" 2>/dev/null; then
          why="the unlock service has this box marked stolen: a restart would not unlock"
        else
          why="the unlock service refused this box: a restart may not unlock"
        fi
        ;;
      tpm) why="the TPM will not sign under this boot: a restart may not unlock" ;;
      *) why="the unlock service could not be asked ($status): a restart may not unlock" ;;
    esac
  fi
  if [ -z "$why" ]; then
    : >"$note"
    move_left_pools
    # tells `commonty enrol` it is done, where a run stopped just after
    # erasing the install's key had not yet
    [ -e "$dir/enrolled" ] || : >"$dir/enrolled"
    exit 0
  fi
  printf '%s\n' "$why" >"$note"
  say "$why"
  exit 1
fi

if ! secure_boot_on; then
  say "Secure Boot is not on with this box's keys yet; keeping the install's key"
  exit 0
fi

if [ ! -s "$dir/sig.priv" ]; then
  primary
  signed_boot_policy
  tpm2_create -Q -C "$work/primary.ctx" -G ecc256:ecdsa-sha256 -L "$work/policy" \
    -a 'fixedtpm|fixedparent|sensitivedataorigin|sign|noda' -u "$dir/sig.pub" -r "$dir/sig.priv"
  flush
fi
primary
tpm2_load -Q -C "$work/primary.ctx" -u "$dir/sig.pub" -r "$dir/sig.priv" -c "$work/sign.ctx"
tpm2_readpublic -Q -c "$work/sign.ctx" -f der -o "$work/spki"
flush
mkdir -p /var/lib/commonty
(umask 022 && base64 -w0 <"$work/spki" >/var/lib/commonty/box-key.spki)

[ -s "$dir/half.priv" ] || seal "$(random_hex)" "$dir/half"
sync
half=$(unseal "$dir/half")
PLACE=$(place_of "$half")

# the service keeps the first half it is given; a run stopped after giving it
# gets the same one back
status=$(ask unlock unlock "$dir/sig")
case $status in
  200) share=$(cat "$work/answer") ;;
  404)
    share=$(random_hex)
    status=$(ask unlock/share "unlock share" "$dir/sig" "$share")
    if [ "$status" != 200 ]; then
      say "the unlock service did not keep the half ($status)"
      exit 1
    fi
    ;;
  403)
    say "waiting for the admin to give the unlock service this box's key"
    exit 0
    ;;
  *)
    say "the unlock service cannot be asked yet ($status)"
    exit 0
    ;;
esac
key=$(xor "$half" "$share")
install_key=$(install_key_read)

mkdir -p /run/commonty
# the system pool last: while it is still under the install's key, the box
# boots with that, and this runs again
for ((i = ${#pools[@]} - 1; i >= 0; i--)); do
  pool=${pools[i]}
  # a data disk that failed or is not there: kept a way in (above)
  if [ "$i" != 0 ] && ! zpool list "$pool" >/dev/null 2>&1; then
    old=$(pool_key_hex "$install_key" "$pool")
    xor "$old" "$(left_pad "$key" "$pool")" >"$dir/left-$pool"
    printf '%s\n' "$old" | age -r "$RECOVERY" -o "$dir/recovery-$pool.age"
    say "$pool is not here: it opens with $dir/recovery-$pool.age until the box has seen it"
    continue
  fi
  move_left "$pool" "$(pool_key_hex "$install_key" "$pool")" "$(pool_key_hex "$key" "$pool")"
  rm -f "$dir/left-$pool" "$dir/recovery-$pool.age"
done
printf '%s\n' "$key" | age -r "$RECOVERY" -o "$dir/recovery.new"
mv "$dir/recovery.new" "$dir/recovery.age"
sync
install_key_erase
: >"$dir/enrolled"
sync
say "enrolled: this box now needs both halves"
