#!/usr/bin/env bash
# The test account, driven in a build of the app against the real fleet
# (docs/internal/test-account.md): under a hidden X display of its own, in
# the account's own folder, nothing heard, the PIN and the other secrets
# read from files and never printed.
#   live.sh signup|seed|reset|check <app>   (an AppImage, or a built commonty-app)
# Settings (each has a default):
#   TEST_ACCOUNT_HOME     the account's app folders   /home/david-bascom/data/test-account-home
#   TEST_ACCOUNT_SECRETS  pin, invite-code, recovery-key, password (mode 600)
#                                                     ~/.config/commonty-os/test-account
#   TEST_ACCOUNT_LIBRARY  what make.sh builds          /home/david-bascom/data/test-account-library
#   TEST_ACCOUNT_ADMIN_KEY  the key for the boxes' logs (check only)
#                                                     ~/.config/commonty-os/keys/spare
#   TEST_ACCOUNT_CLI      the admin's commonty command (check only; the boxes' logs are skipped without it)
# The report is the run's PASS and FAIL lines, also kept as JSON in
# $TEST_ACCOUNT_HOME/reports/<mode>-<time>.json. Exits 0 only when all passed.
set -euo pipefail
mode=${1:?say signup, seed, reset or check}
app=${2:?say which build of the app: an AppImage or commonty-app}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
home=${TEST_ACCOUNT_HOME:-/home/david-bascom/data/test-account-home}
secrets=${TEST_ACCOUNT_SECRETS:-$HOME/.config/commonty-os/test-account}
library=${TEST_ACCOUNT_LIBRARY:-/home/david-bascom/data/test-account-library}
case $mode in signup|seed|reset|check) ;; *) echo "live.sh: say signup, seed, reset or check" >&2; exit 2 ;; esac
app=$(realpath "$app")
[ -x "$app" ] || { echo "live.sh: $app is not a program" >&2; exit 2; }
[ -f "$secrets/pin" ] || { echo "live.sh: no pin in $secrets" >&2; exit 2; }
if [ "$(stat -c %a "$secrets")" != 700 ] || find "$secrets" -type f ! -perm 600 | grep -q .; then
  echo "live.sh: $secrets must be mode 700 and its files 600" >&2; exit 2
fi
mkdir -p "$home/reports"
# the library and its recipe, as this checkout has them
"$repo/tests/fixtures/test-library/make.sh" "$library" > /dev/null
cp "$repo/tests/fixtures/test-library/recipe.json" "$library/recipe.json"

# drawing in software: the hidden display has no GPU. A build from Nix
# takes Mesa from the same nixpkgs as the checkout's
gl=(LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe WEBKIT_DISABLE_DMABUF_RENDERER=1)
case $app in
  /nix/store/*)
    mesa=$(nix build --inputs-from "$repo" nixpkgs#mesa --no-link --print-out-paths | head -1)
    gl+=("__EGL_VENDOR_LIBRARY_FILENAMES=$mesa/share/glvnd/egl_vendor.d/50_mesa.json" "LIBGL_DRIVERS_PATH=$mesa/lib/dri" "LD_LIBRARY_PATH=$mesa/lib") ;;
esac
report=$home/reports/$mode-$(date -u +%Y%m%dT%H%M%SZ).json
started=$(date +%s)
run() {
  # an AppImage unpacks itself: no FUSE needed
  env APPIMAGE_EXTRACT_AND_RUN=1 COMMONTY_LIVE_HOME="$home" COMMONTY_LIVE_SECRETS="$secrets" \
    COMMONTY_LIVE_LIBRARY="$library" COMMONTY_LIVE_REPORT="$report" NO_AT_BRIDGE=1 "${gl[@]}" \
    ~/.local/bin/lapcap nix shell nixpkgs#xvfb-run nixpkgs#ffmpeg-headless nixpkgs#git -c \
    xvfb-run -a -s "-screen 0 1280x800x24 -nolisten tcp" "$app" "--live-check=$mode"
}
set +e
run 2>"$home/reports/$mode-stderr.log" | grep --line-buffered '^live-check: '
status=${PIPESTATUS[0]}
set -e

# the boxes' timing lines for this run's plays (check only)
if [ "$mode" = check ]; then
  cli=${TEST_ACCOUNT_CLI:-}
  key=${TEST_ACCOUNT_ADMIN_KEY:-$HOME/.config/commonty-os/keys/spare}
  if [ -n "$cli" ] && [ -x "$cli" ]; then
    found=0
    for f in "$repo"/fleet/boxes/*.json; do
      box=$(basename "$f" .json)
      lines=$(timeout 60 "$cli" ssh "$box" -i "$key" --repo "$repo" -- \
        journalctl -u commonty-movies -u commonty-storage --since "@$started" -o short-iso --no-pager 2>/dev/null \
        | grep -E "first picture after [0-9]+ ms|took [0-9]+ ms|[0-9]+ ms to " | tail -5) || { echo "live-check: INFO box logs: $box not reached"; continue; }
      if [ -n "$lines" ]; then
        found=$((found + 1))
        printf '%s\n' "$lines" | sed "s/^/live-check: INFO box $box: /"
      fi
    done
    if [ $found -gt 0 ]; then echo "live-check: PASS box logs: timing lines on $found boxes"; else echo "live-check: FAIL box logs: no timing line on any box since the run began"; status=1; fi
  else
    echo "live-check: INFO box logs: skipped (set TEST_ACCOUNT_CLI to the admin's commonty command)"
  fi
fi
echo "live-check: report in $report"
exit "$status"
