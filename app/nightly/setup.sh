#!/usr/bin/env bash
# Put the nightly installer and its timer in place for this user, from this
# checkout: ~/.local/bin/commonty-nightly and ~/.config/systemd/user/.
#   app/nightly/setup.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
install -Dm755 "$here/install.sh" "$HOME/.local/bin/commonty-nightly"
install -Dm644 "$here/commonty-nightly.service" "$HOME/.config/systemd/user/commonty-nightly.service"
install -Dm644 "$here/commonty-nightly.timer" "$HOME/.config/systemd/user/commonty-nightly.timer"
systemctl --user daemon-reload
systemctl --user enable --now commonty-nightly.timer
systemctl --user list-timers commonty-nightly.timer --no-pager
