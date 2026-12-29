# A desktop on a computer (docs/design/compute.md, A desktop), run there by its
# owner's own login (desktop.rs), which puts `set -- <what>` before it:
#   state    says one line: none, installing, ready, or failed and why
#   install  installs it, on and on after this login ended
#   open     joins this login's input and output to the screen
#   end      ends the desktop and all that is open on it
# The screen is a socket in the owner's own /run/user: no port, no password.
set -eu
unit=commonty-desktop
run="/run/user/$(id -u)"
dir="$run/$unit"
screen="$dir/screen"
export XDG_RUNTIME_DIR="$run"
. /etc/os-release
# NixOS: what the system has not, from the owner's own store root
root="$HOME/.local/state/$unit"
if [ "$ID" = nixos ]; then PATH="$root/bin:$PATH"; fi

there() { for c in Xvnc xauth socat dbus-run-session xfce4-session; do command -v "$c" >/dev/null || return 1; done; }
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo -n "$@"; fi; }
installing() { case "$(systemctl show -P ActiveState "$unit-install.service")" in activating | active | reloading) ;; *) return 1 ;; esac; }

state() {
  if installing; then echo installing
  elif there; then echo ready
  elif [ "$(systemctl show -P ActiveState "$unit-install.service")" = failed ]; then
    said=$(as_root journalctl -q -b -u "$unit-install.service" -n 60 -o cat || true)
    why=$(printf '%s\n' "$said" | grep -iE '^ *(E:|error: +[^ ]|failed to|no match|cannot)|no space left' | tail -n 1 | sed 's/^ *//' || true)
    echo "failed ${why:-its system could not install it}"
  else echo none; fi
}

install() {
  if installing || there; then return; fi
  case "$ID" in
    ubuntu | debian)
      # shellcheck disable=SC2016
      how='export DEBIAN_FRONTEND=noninteractive
apt-get -o DPkg::Lock::Timeout=600 update
exec apt-get -o DPkg::Lock::Timeout=600 install -y --no-install-recommends \
  tigervnc-standalone-server xauth socat dbus-daemon xfce4-session xfwm4 xfdesktop4 xfce4-panel xfce4-settings \
  xfce4-terminal xfce4-appfinder thunar mousepad adwaita-icon-theme fonts-dejavu-core fonts-noto-core' ;;
    fedora)
      how='exec dnf install -y --setopt=install_weak_deps=False \
  tigervnc-server-minimal xorg-x11-xauth socat dbus-daemon xfce4-session xfwm4 xfdesktop xfce4-panel xfce4-settings \
  xfce4-terminal xfce4-appfinder Thunar mousepad adwaita-icon-theme dejavu-sans-fonts dejavu-sans-mono-fonts google-noto-sans-fonts' ;;
    nixos)
      # its owner's configuration is not touched: a root of its own in the
      # store, which a garbage collection keeps
      mkdir -p "${root%/*}"
      how="exec nix-build --out-link '$root' -E '
with import (fetchTarball \"https://channels.nixos.org/nixos-26.05/nixexprs.tar.xz\") { };
buildEnv {
  name = \"commonty-desktop\";
  ignoreCollisions = true;
  paths = [ tigervnc xauth socat dbus xfce4-session xfwm4 xfdesktop xfce4-panel xfce4-settings xfconf xfce4-exo xfce4-terminal xfce4-appfinder thunar mousepad adwaita-icon-theme hicolor-icon-theme
    (runCommand \"fonts\" { } \"mkdir -p \$out/etc; ln -s \${makeFontsConf { fontDirectories = [ dejavu_fonts noto-fonts ]; }} \$out/etc/commonty-fonts.conf\") ];
}'" ;;
    *) echo "a desktop cannot be installed on this system" >&2; exit 1 ;;
  esac
  as_root systemctl reset-failed "$unit-install.service" 2>/dev/null || true
  # nix keeps the root for the user who asks
  if [ "$ID" = nixos ]; then set -- --uid="$(id -u)" --setenv=HOME="$HOME" --setenv=PATH="$PATH"; else set --; fi
  as_root systemd-run -q --expand-environment=no --unit="$unit-install" --description="A desktop for this computer" "$@" /bin/sh -c "$how" ||
    installing # begun by another at the same moment
}

# the screen and the desktop on it, one unit: either's end is both's. The
# server would turn away whoever opens it five times: only its owner can
desk='set -eu
umask 077
cd "$dir"
rm -f screen display key
k=$(od -An -tx1 -N16 /dev/urandom | tr -d " \n")
: >key
xauth -q -f key add ":0" . "$k"
Xvnc -displayfd 3 -auth "$dir/key" -rfbport -1 -rfbunixpath "$dir/screen" -rfbunixmode 0600 -SecurityTypes None \
  -BlacklistThreshold 1000000000 -nolisten tcp -nolisten local -AlwaysShared -geometry 1280x800 -depth 24 -desktop "$(cat /proc/sys/kernel/hostname)" 3>display &
x=$!
until [ -s display ]; do kill -0 $x; sleep 0.1; done
export DISPLAY=":$(cat display)" XAUTHORITY="$dir/key" XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=XFCE
xauth -q -f key add "$DISPLAY" . "$k"
cd "$HOME"
dbus-run-session xfce4-session || true
kill $x'

greets() { socat -u OPEN:/dev/null "UNIX-CONNECT:$screen" 2>/dev/null; }

open() {
  there || { echo "it has no desktop yet" >&2; exit 1; }
  if ! greets; then
    umask 077
    mkdir -p "$dir" "$run/systemd/user"
    # it stays when the last login ends
    loginctl enable-linger 2>/dev/null || as_root loginctl enable-linger "$(id -un)"
    printf '%s\n' "$desk" >"$dir/desk.$$"
    {
      printf '[Unit]\nDescription=Commonty desktop\n[Service]\nExecStart=/bin/sh %s/desk\nTimeoutStopSec=5\n' "$dir"
      printf 'Environment="dir=%s" "PATH=%s"\n' "$dir" "$PATH"
      if [ "$ID" = nixos ]; then
        printf 'Environment="XDG_DATA_DIRS=%s/share:/run/current-system/sw/share" "XDG_CONFIG_DIRS=%s/etc/xdg:/etc/xdg" "FONTCONFIG_FILE=%s/etc/commonty-fonts.conf"\n' "$root" "$root" "$root"
      fi
    } >"$dir/unit.$$"
    mv -f "$dir/desk.$$" "$dir/desk"
    mv -f "$dir/unit.$$" "$run/systemd/user/$unit.service"
    systemctl --user daemon-reload
    # two that open at once start it once
    systemctl --user start "$unit.service"
    n=0
    until greets; do
      n=$((n + 1))
      if [ "$n" -gt 200 ] || ! systemctl --user is-active -q "$unit.service"; then echo "its desktop did not start" >&2; exit 1; fi
      sleep 0.1
    done
  fi
  exec socat STDIO "UNIX-CONNECT:$screen"
}

case "$1" in
  state) state ;;
  install) install; state ;;
  open) open ;;
  end) systemctl --user stop "$unit.service" 2>/dev/null || true ;;
esac
