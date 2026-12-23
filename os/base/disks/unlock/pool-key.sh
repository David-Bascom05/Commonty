# usage: commonty-pool-key <pool>
# The key of a data pool whose disk was plugged in after boot (../back.sh),
# made as at boot from this box's two halves and left at
# /run/commonty/<pool>.key for whoever asked, who removes it.
dir=/boot/commonty/unlock
pool=$1

# not under the box's key yet: the enrolment's own run moves it (enrol.sh)
if [ -e "$dir/left-$pool" ]; then
  say "$pool is not under the box's key yet: left to the enrolment"
  exit 1
fi
if ! half=$(unseal "$dir/half"); then
  say "the TPM will not open this box's half under this boot"
  exit 1
fi
PLACE=$(place_of "$half")
status=$(ask unlock unlock "$dir/sig")
if [ "$status" != 200 ] || ! key=$(xor "$half" "$(cat "$work/answer")"); then
  say "$pool: the unlock service did not give its half ($status)"
  exit 1
fi
mkdir -p /run/commonty
write_pool_key "$key" "$pool" "/run/commonty/$pool.key"
