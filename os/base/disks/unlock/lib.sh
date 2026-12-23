# Shared by the three things that touch the disk key (os/base/disks/unlock).
# The key is 32 bytes, held as hex. Once enrolled it is never stored: it is
# the xor of a half sealed in this TPM and a half the unlock service keeps,
# so either alone says nothing about it.
export TPM2TOOLS_TCTI=device:/dev/tpmrm0
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

say() {
  echo "unlock: $*"
  if [ -n "${CONSOLE:-}" ]; then echo "unlock: $*" >/dev/console 2>/dev/null || true; fi
}

random_hex() { openssl rand -hex 32; }

xor() {
  local a=$1 b=$2 out='' byte i
  [ "${#a}" = 64 ] && [ "${#b}" = 64 ] || return 1
  for ((i = 0; i < 64; i += 2)); do
    printf -v byte '%02x' "$((16#${a:i:2} ^ 16#${b:i:2}))"
    out+=$byte
  done
  echo "$out"
}

# each pool has its own key, made from the box's
write_pool_key() {
  local key=$1 pool=$2 file=$3
  openssl kdf -keylen 32 -kdfopt digest:SHA256 -kdfopt "hexkey:$key" \
    -kdfopt salt:commonty -kdfopt "info:pool:$pool" -binary -out "$file" HKDF
}

# <hex> <file>: as bytes
hex_to_file() {
  local i
  for ((i = 0; i < ${#1}; i += 2)); do printf '%b' "\\x${1:i:2}"; done >"$2"
}

# <box key> <pool>: that pool's key, as hex
pool_key_hex() {
  write_pool_key "$1" "$2" "$work/pool.key"
  od -An -v -tx1 "$work/pool.key" | tr -d ' \n'
  rm -f "$work/pool.key"
}

efi_flag() {
  local f=/sys/firmware/efi/efivars/$1-8be4df61-93ca-11d2-aa0d-00e098032b8c
  [ -r "$f" ] && [ "$(od -An -tu1 -j4 -N1 "$f" | tr -d ' ')" = "$2" ]
}

secure_boot_on() { efi_flag SecureBoot 1 && efi_flag SetupMode 0; }

# The install's one-time key lives in the TPM's own storage, never on a disk:
# between install and enrolment anything running on this machine can read it,
# and once erased there is no copy left to recover
install_key_index=0x01800c0e

install_key_present() { tpm2_nvreadpublic "$install_key_index" >/dev/null 2>&1; }

install_key_erase() {
  if install_key_present; then tpm2_nvundefine -Q "$install_key_index" -C o; fi
}

# <hex>
install_key_store() {
  local i
  install_key_erase
  tpm2_nvdefine -Q "$install_key_index" -C o -s 32 -a 'ownerread|ownerwrite'
  for ((i = 0; i < 64; i += 2)); do printf '%b' "\\x${1:i:2}"; done |
    tpm2_nvwrite -Q "$install_key_index" -C o -i -
}

install_key_read() {
  tpm2_nvread "$install_key_index" -C o -s 32 | od -An -v -tx1 | tr -d ' \n'
}

flush() { tpm2_flushcontext -t >/dev/null 2>&1 || true; }

primary() { tpm2_createprimary -Q -C o -G ecc256 -c "$work/primary.ctx"; }

# a TPM policy: only under the Secure Boot state of this boot (PCR 7)
signed_boot_policy() {
  tpm2_startauthsession -Q -S "$work/trial.ctx"
  tpm2_policypcr -Q -S "$work/trial.ctx" -l "$PCR_BANK:7" -L "$work/policy"
  tpm2_flushcontext "$work/trial.ctx"
}

signed_boot_session() {
  tpm2_startauthsession -Q --policy-session -S "$work/session.ctx"
  tpm2_policypcr -Q -S "$work/session.ctx" -l "$PCR_BANK:7"
}

end_session() { tpm2_flushcontext "$work/session.ctx" >/dev/null 2>&1 || true; }

# seal <hex> <files>, to be opened only under this signed boot
seal() {
  primary
  signed_boot_policy
  printf '%s' "$1" | tpm2_create -Q -C "$work/primary.ctx" -L "$work/policy" \
    -a 'fixedtpm|fixedparent|noda' -i - -u "$2.pub" -r "$2.priv"
  flush
}

# unseal <files>; prints the hex
unseal() {
  local result=0
  primary || return 1
  tpm2_load -Q -C "$work/primary.ctx" -u "$1.pub" -r "$1.priv" -c "$work/object.ctx" || return 1
  signed_boot_session || return 1
  tpm2_unseal -c "$work/object.ctx" -p "session:$work/session.ctx" || result=1
  end_session
  flush
  return "$result"
}

router() {
  local gateway
  gateway=$(ip -4 route show default 2>/dev/null | awk '{print $3; exit}')
  [ -n "$gateway" ] || return 0
  ping -c1 -W1 "$gateway" >/dev/null 2>&1 || true
  ip -4 neigh show "$gateway" 2>/dev/null | awk '/lladdr/ {print tolower($5); exit}'
}

sign() {
  local files=$1 result=0
  primary || return 1
  tpm2_load -Q -C "$work/primary.ctx" -u "$files.pub" -r "$files.priv" -c "$work/sign.ctx" || return 1
  signed_boot_session || return 1
  tpm2_sign -Q -c "$work/sign.ctx" -g sha256 -s ecdsa -f plain -p "session:$work/session.ctx" \
    -o "$work/signature" "$work/message" || result=1
  end_session
  flush
  return "$result"
}

# place_of <half>: the key the unlock service keeps where this box was under
# (docs/design/addresses.md, Unlock). Made from the TPM's half, so only this
# box under its own signed boot has it; the service never writes it.
place_of() {
  printf 'commonty unlock place v1\0%s' "$1" | openssl dgst -sha256 -r | cut -c1-64
}

# ask <path> <words signed> <box's key files> [share]
# A request signed by this box's TPM key, with its place ($PLACE, from
# place_of). Prints the HTTP status, 000 for no answer, or "tpm" when the TPM
# would not sign; the answer's body is left in $work/answer.
ask() {
  local path=$1 words=$2 files=$3 share=${4:-} at last field signature
  at=$(date +%s)
  if [ -n "$share" ]; then
    field=share last=$share
  else
    field=mac last=$(router)
  fi
  printf 'commonty %s v1\0%s\0%s\0%s' "$words" "$BOX" "$at" "$last" >"$work/message"
  sign "$files" || {
    echo tpm
    return 0
  }
  signature=$(base64 -w0 <"$work/signature" | tr '+/' '-_' | tr -d '=')
  : >"$work/answer"
  curl -sS --max-time 20 -o "$work/answer" -w '%{http_code}' -X POST "$URL/api/$path" \
    -H 'content-type: application/json' \
    --data "{\"box\":\"$BOX\",\"at\":$at,\"$field\":\"$last\",\"sig\":\"$signature\",\"place\":\"${PLACE:-}\"}" \
    2>"$work/error" || cat "$work/error" >&2
}
