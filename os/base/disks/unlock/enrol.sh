# On the running box. While the install's key is still there: make the TPM's
# signing key and half under this signed boot, give the unlock service the
# other half, move the pools to the key the two make, and erase the install's.
# Safe to stop anywhere and run again. Afterwards: check in, so the service
# knows where home is and the box knows it can still unlock.
#
# From the wrapper: BOX, URL, RECOVERY, POOLS.
read -r -a pools <<<"$POOLS"
dir=/boot/commonty/unlock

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

mkdir -p /run/commonty
# the system pool last: while it is still under the install's key, the box
# boots with that, and this runs again
for ((i = ${#pools[@]} - 1; i >= 0; i--)); do
  pool=${pools[i]}
  # a data disk that failed or is gone: storage repairs its pieces elsewhere
  if [ "$i" != 0 ] && ! zpool list "$pool" >/dev/null 2>&1; then
    say "$pool is not here: left as it was"
    continue
  fi
  write_pool_key "$key" "$pool" "/run/commonty/$pool.new"
  # stopped here before: this pool is under the new key and shut
  if [ "$(zfs get -H -o value keystatus "$pool/enc")" != available ]; then
    zfs load-key -L "file:///run/commonty/$pool.new" "$pool/enc"
  fi
  zfs change-key -o keyformat=raw -o "keylocation=file:///run/commonty/$pool.new" "$pool/enc"
  zfs set "keylocation=file:///run/commonty/$pool.key" "$pool/enc"
  rm -f "/run/commonty/$pool.new"
done
printf '%s\n' "$key" | age -r "$RECOVERY" -o "$dir/recovery.new"
mv "$dir/recovery.new" "$dir/recovery.age"
sync
install_key_erase
: >"$dir/enrolled"
sync
say "enrolled: this box now needs both halves"
