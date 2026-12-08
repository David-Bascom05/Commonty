#!/bin/bash
# In the provisioning VM, as root, from commonty-provision.service: one stage
# of GitHub's Packer template (plan.sh), run the way Packer runs it: each
# script uploaded to /tmp and started through the `packer` user's sudo, the
# Vars inline. The network is the build's replay server (replay.py): every
# name resolves to it and its CA is trusted until the stage ends.
set -uo pipefail
P=/run/commonty-payload
STATUS=/dev/disk/by-id/virtio-commonty-status
RESULTS=/dev/disk/by-id/virtio-commonty-results
stage=$(cat $P/stage)
echo "commonty-provision: stage $stage"

finish() {
  local code=$1
  echo "commonty-provision: stage $stage exit $code"
  # results: the files a stage hands back (the software report, test results)
  if [ -s /run/commonty-results.list ]; then
    tar -C / -cf "$RESULTS" -T /run/commonty-results.list 2>/dev/null || true
  fi
  trust_off
  # the unit as the next stage needs it (the seed's first version waited
  # for cloud-final, which multi-user.target waits for: a cycle)
  sed -i '/^After=/s/ cloud-final.service//' /etc/systemd/system/commonty-provision.service 2>/dev/null || true
  printf 'COMMONTY-STATUS %d\n' "$code" > "$STATUS"
  sync
  fstrim -av || true
  systemctl poweroff --force
  exit "$code"
}

trust_off() {
  rm -f /usr/local/sbin/ssh-keyscan
  rm -f /usr/local/share/ca-certificates/commonty-image-build.crt /etc/sudoers.d/zz-commonty-build
  update-ca-certificates --fresh >/dev/null 2>&1 || true
  rm -rf /run/systemd/resolved.conf.d/commonty.conf
}

# Packer's VM has 16 GiB; this one gets swap on a disk of its own
mkswap /dev/disk/by-id/virtio-commonty-swap >/dev/null && swapon /dev/disk/by-id/virtio-commonty-swap || true

# names: all to the replay server
python3 $P/dns.py 127.0.1.53 10.0.2.100 &
mkdir -p /run/systemd/resolved.conf.d
printf '[Resolve]\nDNS=127.0.1.53\nDomains=~.\n' > /run/systemd/resolved.conf.d/commonty.conf
systemctl restart systemd-resolved
for link in $(ls /sys/class/net); do
  [ "$link" = lo ] && continue
  resolvectl dns "$link" 127.0.1.53 || true
  resolvectl domain "$link" '~.' || true
done
for _ in $(seq 30); do getent ahostsv4 archive.ubuntu.com | grep -q 10.0.2.100 && break; sleep 1; done
getent ahostsv4 archive.ubuntu.com | grep -q 10.0.2.100 || {
  echo "commonty-provision: no name resolution"; resolvectl status; ss -ulpn; getent ahostsv4 archive.ubuntu.com; finish 90; }

# trust the replay server for the stage
install -m644 $P/ca.crt /usr/local/share/ca-certificates/commonty-image-build.crt
update-ca-certificates >/dev/null
CA=/usr/local/share/ca-certificates/commonty-image-build.crt
BUNDLE=/etc/ssl/certs/ca-certificates.crt
export NODE_EXTRA_CA_CERTS=$CA REQUESTS_CA_BUNDLE=$BUNDLE
printf 'Defaults env_keep += "NODE_EXTRA_CA_CERTS REQUESTS_CA_BUNDLE"\n' > /etc/sudoers.d/zz-commonty-build
chmod 440 /etc/sudoers.d/zz-commonty-build

# SSH host keys from the recording (keyscan.sh)
install -m755 $P/keyscan.sh /usr/local/sbin/ssh-keyscan

# Packer's ssh user
if ! id packer >/dev/null 2>&1; then
  useradd -m -s /bin/bash packer
  printf 'packer ALL=(ALL) NOPASSWD:ALL\nDefaults:packer !requiretty\n' > /etc/sudoers.d/90-commonty-packer
  chmod 440 /etc/sudoers.d/90-commonty-packer
fi
SRC=$P/runner-images/images/ubuntu
n=0

session() {
  # the user's ssh session: /etc/environment through pam_env, home as cwd
  local user=$1; shift
  local path
  path=$(sed -n 's/^PATH=//p' /etc/environment | tr -d '"' | head -1)
  runuser -u "$user" -- env -i HOME="/home/$user" USER="$user" LOGNAME="$user" SHELL=/bin/bash \
    PATH="${path:-/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin}" LANG=C.UTF-8 \
    NODE_EXTRA_CA_CERTS="$NODE_EXTRA_CA_CERTS" REQUESTS_CA_BUNDLE="$REQUESTS_CA_BUNDLE" \
    bash -c "set -a; . /etc/environment; set +a; cd ~ && $*"
}

upload() {
  local dest=$2
  if [ -d "$dest" ]; then cp -r "$1" "$dest/"; else cp -r "$1" "$dest"; fi
  chown -R packer:packer "$dest"
}

# script <execute command, {{ .Path }} for the script> <Vars> <scripts...>
script() {
  local execute=$1 vars=$2; shift 2
  local s
  for s in "$@"; do
    n=$((n + 1))
    local path=/tmp/script_$n.${s##*.}
    install -m755 -o packer -g packer "$SRC/scripts/build/$s" "$path"
    echo "==> provisioner: $s"
    local cmd=${execute//'{{ .Vars }}'/$vars}
    cmd=${cmd//'{{ .Path }}'/$path}
    if ! session packer "$cmd"; then
      echo "==> provisioner failed: $s"
      finish 1
    fi
    rm -f "$path"
  done
}

inline() {
  local execute=$1 vars=$2; shift 2
  n=$((n + 1))
  local path=/tmp/script_$n.sh
  { echo '#!/bin/sh -e'; printf '%s\n' "$@"; } > "$path"
  chown packer:packer "$path"; chmod 755 "$path"
  echo "==> provisioner: inline $*"
  local cmd=${execute//'{{ .Vars }}'/$vars}
  cmd=${cmd//'{{ .Path }}'/$path}
  session packer "$cmd" || { echo "==> provisioner failed: inline"; finish 1; }
  rm -f "$path"
}

results() { printf '%s\n' "$@" | sed 's|^/||' >> /run/commonty-results.list; }

ROOT='sudo sh -c '"'"'{{ .Vars }} {{ .Path }}'"'"
PWSH='sudo sh -c '"'"'{{ .Vars }} pwsh -f {{ .Path }}'"'"
USER_SH='/bin/sh -c '"'"'{{ .Vars }} {{ .Path }}'"'"

# shellcheck source=plan.sh
source $P/plan.sh
finish 0
