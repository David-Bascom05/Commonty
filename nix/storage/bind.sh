# The box's TPM key vouches for its storage key: signs the key's public half
# with the box's name, as owners and the storage Worker check it
# (storage/net/src/tpm.rs). Before the piece server starts; a box not yet
# enrolled has no TPM key, and its server runs unvouched.
#
# From the wrapper: BOX, KEY_FILE, TPM_KEY, PCR_BANK, CONFIG.
if [ ! -s "$TPM_KEY.priv" ]; then
  say "no TPM key yet at $TPM_KEY: this box's storage key is not vouched for"
  exit 0
fi
key=$(COMMONTY_STORAGE_BOX_CONFIG=$CONFIG commonty-storage-box key)
printf 'commonty storage key v1\0%s\0%s' "$BOX" "$key" >"$work/message"
if ! sign "$TPM_KEY"; then
  say "the TPM would not sign this box's storage key"
  exit 0
fi
base64 -w0 <"$work/signature" | tr '+/' '-_' | tr -d '=' >"$KEY_FILE.tpm.new"
chmod 644 "$KEY_FILE.tpm.new"
mv "$KEY_FILE.tpm.new" "$KEY_FILE.tpm"
