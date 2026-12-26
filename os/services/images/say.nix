# The image builders' word on each build (docs/design/images.md, Building),
# for the control agent to report: `say <name> <state> [reason]` writes
# /var/lib/commonty-image-builds/<use>-<name>.json; `kept` says the same,
# but once an image has been ready on this box it stays ready (the one
# before is used), the reason saying why the newer one is not. <name> is
# the fleet image's (core/ci/workflow/fleet).
use: ''
  builds=/var/lib/commonty-image-builds
  mkdir -p "$builds"
  chmod 0755 "$builds"
  say() {
    jq -cn --arg i "commonty/$1" --arg u ${use} --arg s "$2" --arg r "''${3:-}" --argjson t "$(date +%s)" \
      '{image: $i, use: $u, state: $s, reason: ($r | .[0:200]), at: $t}' > "$builds/${use}-$1.json.new"
    chmod 0644 "$builds/${use}-$1.json.new"
    mv "$builds/${use}-$1.json.new" "$builds/${use}-$1.json"
    if [ "$2" = ready ]; then touch "$builds/${use}-$1.ready"; fi
  }
  # whether a build taking $1 GiB may start: computers running on the box
  # keep their memory, and the build waits (one GiB over, for the rest)
  room() {
    systemctl is-active --quiet 'commonty-computer-*.service' 2>/dev/null || return 0
    local k v _
    while read -r k v _; do
      if [ "$k" = MemAvailable: ]; then
        (( v >= ($1 + 1) * 1048576 ))
        return
      fi
    done < "''${MEMINFO:-/proc/meminfo}"
  }
  kept() {
    if [ -e "$builds/${use}-$1.ready" ]; then
      say "$1" ready "a newer build: $3"
    else
      say "$1" "$2" "$3"
    fi
  }
''
