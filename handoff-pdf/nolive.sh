# no test reaches the live service: sourced by every script and shell that runs tests or the app
export NO_PROXY="$NO_PROXY,.commonty.org,commonty.org" no_proxy="$no_proxy,.commonty.org,commonty.org"
grep -q 'commonty.org' /etc/hosts || { python3 /tmp/claude-0/s/717318220318/scratchpad/ed/.github/no_live.py >/dev/null 2>&1; grep -q 'commonty.org' /etc/hosts || { echo "live service not blocked"; exit 1; }; }
export WALK_VIDEO=/tmp/claude-0/s/717318220318/scratchpad/samples/walk-pixel.mp4 WALK_SOUND=/tmp/claude-0/s/717318220318/scratchpad/samples/walk-sound.m4a
