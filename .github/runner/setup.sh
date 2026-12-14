#!/usr/bin/env bash
# Sets up this machine as the repository's KVM runner for VM tests:
#   sudo .github/runner/setup.sh
# An unprivileged gh-runner user in the kvm group, the pinned GitHub runner
# in a root-owned directory it cannot change, and commonty-gh-runner.service
# (one job per registration, MemoryMax). It registers nothing and starts
# nothing: that needs the token described in docs/design/repository-ci.md,
# VM tests. Run again to update; what is already right stays.
set -euo pipefail
version=2.339.0
sha256=f0838d46be1acab720e7d01fdb60ff7b3b5b6c763c3de9d045aadfcbbb4a1599
here=$(cd "$(dirname "$0")" && pwd)
# the runner's files: root's alone. Its logs (_diag) are the one place in it
# the runner writes; jobs work in gh-runner's home
dir=/opt/commonty-gh-runner
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)" >&2; exit 1; }
for tool in curl jq runuser systemctl sha256sum tar; do
  command -v "$tool" >/dev/null || { echo "needs $tool" >&2; exit 1; }
done
[ -c /dev/kvm ] || { echo "no /dev/kvm" >&2; exit 1; }
[ -S /nix/var/nix/daemon-socket/socket ] || { echo "needs a multi-user Nix (nix-daemon)" >&2; exit 1; }
# the VM tests are built by the nix-daemon: it must have a memory ceiling
max=$(systemctl show nix-daemon -p MemoryMax --value)
if [ -z "$max" ] || [ "$max" = infinity ]; then
  echo "nix-daemon has no MemoryMax; set one (systemctl edit nix-daemon) before VM tests run here" >&2
  exit 1
fi
grep -Eq '^[[:space:]]*(extra-)?system-features[[:space:]]*=.*kvm' /etc/nix/nix.conf ||
  echo "note: /etc/nix/nix.conf names no kvm system feature; the VM tests need it"

id gh-runner >/dev/null 2>&1 ||
  useradd --system --home-dir /var/lib/gh-runner --create-home --shell /usr/sbin/nologin gh-runner
usermod -a -G kvm gh-runner
install -d -o gh-runner -g gh-runner -m 0750 /var/lib/gh-runner
install -d -m 0700 /etc/credstore

# a real directory, root's, nobody else's to write
for d in /opt "$dir"; do
  if [ -e "$d" ] || [ -L "$d" ]; then
    [ -d "$d" ] && [ ! -L "$d" ] || { echo "$d is not a plain directory" >&2; exit 1; }
  fi
done
install -d -o root -g root -m 0755 "$dir"
[ "$(stat -c '%u %a' "$dir")" = "0 755" ] || { echo "$dir is not root's alone" >&2; exit 1; }
install -d -o gh-runner -g gh-runner -m 0750 "$dir/_diag"

if [ "$(cat "$dir/.version" 2>/dev/null)" != "$version" ]; then
  tarball=$(mktemp)
  trap 'unlink "$tarball"' EXIT
  curl -fsSL -o "$tarball" "https://github.com/actions/runner/releases/download/v$version/actions-runner-linux-x64-$version.tar.gz"
  echo "$sha256  $tarball" | sha256sum -c --quiet
  tar -xzf "$tarball" -C "$dir" --no-same-owner --no-overwrite-dir
  chown -R root:root "$dir/bin" "$dir/externals"
  # root's directory holds no link, so this write follows none
  printf '%s\n' "$version" >"$dir/.version"
fi

install -d -m 0755 /usr/local/lib/commonty-gh-runner
install -m 0755 "$here/register" "$here/clean" /usr/local/lib/commonty-gh-runner/
install -m 0644 "$here/commonty-gh-runner.service" /etc/systemd/system/commonty-gh-runner.service
systemctl daemon-reload
echo "installed, not registered. Next: docs/design/repository-ci.md, VM tests"
