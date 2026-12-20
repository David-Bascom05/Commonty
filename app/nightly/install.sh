#!/usr/bin/env bash
# The app on David's laptop, from the release train's nightly build
# (docs/internal/releases.md, The release train): the newest AppImage the
# release workflow built on a schedule from a commit main's checks passed,
# checked end to end with the test account, then David's app data backed up,
# the AppImage put in place (the previous one kept as .bak) and the running
# app restarted. Run by commonty-nightly.timer; by hand: commonty-nightly [--dry-run]
#
# Never installs without the test-account check passing. Exits 0 when GitHub
# or the network is not there: the next run tries again. A failure or an
# install is the one notification; the log is in $DATA.
set -euo pipefail
DATA=${COMMONTY_NIGHTLY_DATA:-/home/david-bascom/data/release-train}
APP=${COMMONTY_NIGHTLY_APP:-/home/david-bascom/Applications/Commonty.AppImage}
APPDATA=${COMMONTY_NIGHTLY_APPDATA:-$HOME/.local/share/org.commonty.app}
REPO=David-Bascom05/Commonty
ARTIFACT=nightly-app-linux-x86_64
# the scheduled builds; workflow_dispatch to try a dry run's build by hand
EVENT=${COMMONTY_NIGHTLY_EVENT:-schedule}
dry=; [ "${1:-}" = --dry-run ] && dry=1
mkdir -p "$DATA/nightly"
exec 9>"$DATA/nightly.lock"
flock -n 9 || { echo "another run holds $DATA/nightly.lock"; exit 0; }
log=$DATA/nightly-$(date +%Y%m%d-%H%M%S).log
exec > >(tee -a "$log") 2>&1
say() { echo "$(date -Is) $*"; }
tell() {
  say "NOTICE: $1"
  [ -n "$dry" ] || notify-send --app-name=Commonty "Commonty nightly" "$1" 2>/dev/null || true
}
failed() { tell "failed: $1 (log: $log)"; exit 1; }
state=$DATA/nightly.state
installed=$(sed -n 's/^installed=//p' "$state" 2>/dev/null || true)
held=$(sed -n 's/^held=//p' "$state" 2>/dev/null || true)
remember() { printf 'installed=%s\nheld=%s\n' "$1" "$2" > "$state.new" && mv "$state.new" "$state"; }

if ! gh api rate_limit --jq .rate.remaining > /dev/null 2>&1; then
  say "GitHub not reachable (network or gh auth): next time"
  exit 0
fi

# the newest scheduled run of the release workflow on main, of this
# repository, that left the build
run=''
for id in $(gh api "repos/$REPO/actions/workflows/release.yml/runs?branch=main&event=$EVENT&per_page=30" \
  --jq ".workflow_runs[] | select(.head_repository.full_name == \"$REPO\" and .path == \".github/workflows/release.yml\") | .id"); do
  if gh api "repos/$REPO/actions/runs/$id/artifacts" \
    --jq ".artifacts[] | select(.name == \"$ARTIFACT\" and (.expired | not)) | .id" | grep -q .; then
    run=$id
    break
  fi
done
[ -n "$run" ] || { say "no nightly build yet"; exit 0; }
dir=$DATA/nightly/$run
if [ ! -f "$dir/SHA256SUMS" ]; then
  mkdir -p "$dir"
  gh run download "$run" -R "$REPO" -n "$ARTIFACT" -D "$dir" || failed "downloading run $run's build"
fi
(cd "$dir" && sha256sum --quiet -c SHA256SUMS) || failed "run $run's build does not match its SHA256SUMS"
rev=$(cat "$dir/rev")
[[ "$rev" =~ ^[0-9a-f]{40}$ ]] || failed "run $run names no commit"
say "newest nightly: run $run, commit $rev"
if [ "$rev" = "$installed" ]; then
  say "already installed"
  exit 0
fi

# the commit, as the checks and the test account saw it: a clone of its own,
# never David's checkout
src=$DATA/repo
if [ ! -d "$src/.git" ]; then
  git clone -q --filter=blob:none "https://github.com/$REPO" "$src" || { say "cloning failed: next time"; exit 0; }
fi
git -C "$src" fetch -q origin main || { say "fetching failed: next time"; exit 0; }
# the gate as main has it now: an older commit may predate it
git -C "$src" show origin/main:.github/release/gate.py > "$DATA/gate.py"
python3 "$DATA/gate.py" check "$rev" || failed "$rev has not passed main's checks"
git -C "$src" checkout -q --detach "$rev"

check=$src/tests/test-account/live.sh
if [ ! -x "$check" ]; then
  # the hook: nothing is installed until the test account can check it
  if [ "$held" != "$rev" ]; then
    tell "not installed: $rev has no test-account check (tests/test-account/live.sh)"
    [ -n "$dry" ] || remember "$installed" "$rev"
  fi
  exit 0
fi
appimage=$dir/Commonty.AppImage
chmod +x "$appimage"
say "the test account checks $appimage"
if ! TEST_ACCOUNT_CLI=${TEST_ACCOUNT_CLI:-} "$check" check "$appimage"; then
  failed "the test-account check failed for $rev: nothing installed"
fi
if [ -n "$dry" ]; then
  say "dry run: would back up $APPDATA and install $rev"
  exit 0
fi

# David's app data, as it was before this build
backup=/home/david-bascom/data/appdata-before-$(date +%F)
[ -e "$backup" ] && backup=$backup-$(date +%H%M%S)
mkdir -p "$backup"
[ -d "$APPDATA" ] && cp -a "$APPDATA" "$backup/"
[ -d "$HOME/.config/org.commonty.app" ] && cp -a "$HOME/.config/org.commonty.app" "$backup/config"
say "app data backed up to $backup"

# the app as it runs now: the processes started from this AppImage, by exact PID
pids=()
for p in /proc/[0-9]*; do
  pid=${p#/proc/}
  [ "$(stat -c %u "$p" 2>/dev/null)" = "$(id -u)" ] || continue
  if tr '\0' '\n' < "$p/environ" 2>/dev/null | grep -qx "APPIMAGE=$APP"; then
    case "$(readlink "$p/exe" 2>/dev/null)" in
      */usr/bin/commonty-app) pids+=("$pid") ;;
    esac
  fi
done

cp "$appimage" "$APP.new"
chmod +x "$APP.new"
[ -e "$APP" ] && mv -f "$APP" "$APP.bak"
mv "$APP.new" "$APP"
say "installed $rev at $APP (the one before: $APP.bak)"

if [ ${#pids[@]} -gt 0 ]; then
  say "restarting the app (PID ${pids[*]})"
  kill -TERM "${pids[@]}" 2>/dev/null || true
  for _ in $(seq 30); do
    alive=0
    for pid in "${pids[@]}"; do kill -0 "$pid" 2>/dev/null && alive=1; done
    [ "$alive" = 0 ] && break
    sleep 1
  done
  for pid in "${pids[@]}"; do kill -0 "$pid" 2>/dev/null && kill -KILL "$pid" 2>/dev/null; done
  env -u CLAUDECODE -u CLAUDE_CODE_CHILD_SESSION setsid -f "$APP" > /dev/null 2>&1 < /dev/null
fi
remember "$rev" ""
tell "installed ${rev:0:12} (app data backed up to $backup)"
