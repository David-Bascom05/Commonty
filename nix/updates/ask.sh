# Ask the alerts service whether this box may start a release yet (workers/alerts,
# docs/design/os.md, Update order and reboots). The question carries the
# release exactly as the admin signed it, and is signed with the box's TPM key
# as reports are. Prints the answer; fails when there is none.
#
# Arguments: the release file and its signature. From the wrapper: BOX, ALERTS,
# PCR_BANK.
dir=/boot/commonty/unlock
jq -cn --rawfile release "$1" --rawfile releaseSig "$2" '{release: $release, releaseSig: $releaseSig}' |
  tr -d '\n' >"$work/question"
at=$(date +%s)
printf 'commonty rollout v1\0%s\0%s\0%s' "$BOX" "$at" "$(sha256sum <"$work/question" | cut -d' ' -f1)" >"$work/message"
if ! sign "$dir/sig"; then
  echo "the TPM would not sign the question" >&2
  exit 1
fi
signature=$(base64 -w0 <"$work/signature" | tr '+/' '-_' | tr -d '=')
jq -cn --arg box "$BOX" --argjson at "$at" --arg sig "$signature" --rawfile question "$work/question" \
  '{box: $box, at: $at, sig: $sig, question: $question}' |
  curl -sS --fail --max-time 20 -H 'content-type: application/json' --data-binary @- "$ALERTS/api/rollout"
