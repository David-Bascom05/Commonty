#!/usr/bin/env bash
# By hand: by hand: a booted image and the network
# Real workflows from popular public repositories in the full Ubuntu image
# (core/ci/images/ubuntu-full), the way a job runs them: the image booted
# as the executor boots it, the pinned engine run as `runner` through the
# image's own wrapper, with the internet. Not a Nix check (it needs the
# network): run by hand on the laptop's VM lane, the result per workflow
# printed, the whole console kept.
#   ubuntu-full-workflows.sh <image disk.qcow2> <work dir>
# The image is never written: the run boots a throwaway overlay of it.
set -euo pipefail
image=$1; work=$2
mkdir -p "$work"
overlay=$work/overlay.qcow2
[ -e "$overlay" ] && { echo "$overlay exists"; exit 1; }
qemu-img create -q -f qcow2 -F qcow2 -b "$(readlink -f "$image")" "$overlay" 200G

# repository, workflow file, job: each run whole, every matrix leg (JOBS:
# a file of other lines)
[ -n "${JOBS:-}" ] && cp "$JOBS" "$work/jobs" || cat > "$work/jobs" <<'EOF'
sindresorhus/slugify .github/workflows/main.yml test
pallets/markupsafe .github/workflows/tests.yaml tests
spf13/cobra .github/workflows/test.yml lic-headers
google/gson .github/workflows/build.yml build
rack/rack .github/workflows/test.yaml test
EOF

cat > "$work/inside.sh" <<'EOF'
#!/bin/bash
# in the image, as root at boot: each job as the executor runs it
# the console through systemd (a direct write to ttyS0 ends when its getty
# starts), and a copy kept for after
exec > >(tee -a /var/log/commonty-try.log) 2>&1
engine=$(jq -r .engine /etc/commonty-ci/guest.json)
path=$(jq -r .path /etc/commonty-ci/guest.json)
root=/var/lib/commonty-ci
growpart /dev/vda 1 || true; resize2fs "$(findmnt -no SOURCE /)" || true
while read -r repo workflow job; do
  cd /; rm -rf $root; mkdir -p $root/artifacts
  git clone -q --depth 50 "https://github.com/$repo" $root/workspace
  cd $root/workspace
  start=$(date +%s)
  env -i PATH="$path" HOME=$root/workspace/.ci-home CI=true WRKFLW_FRESH_WORKSPACE=1 WRKFLW_EVERY_MATRIX_LEG=1 \
    "$engine" run --runtime emulation --fresh-workspace --every-matrix-leg --job "$job" --no-record \
    --event push --branch main --changed-files "$(git ls-files | grep -v '^docs/' | head -1)" "$workflow" > /root/run.log 2>&1
  code=$?
  sed "s|^|$repo: |" /root/run.log | tail -400
  echo "COMMONTY-RESULT $repo $job exit $code in $(( $(date +%s) - start ))s"
done < /opt/commonty-try/jobs
echo COMMONTY-DONE
systemctl poweroff --force
EOF

cat > "$work/try.service" <<'EOF'
[Unit]
Description=Commonty: real workflows in this image
After=network-online.target docker.service
Wants=network-online.target
[Service]
Type=oneshot
ExecStart=/bin/bash /opt/commonty-try/inside.sh
StandardOutput=journal+console
TimeoutStartSec=infinity
[Install]
WantedBy=multi-user.target
EOF

guestfish -a "$overlay" -i <<EOF
mkdir-p /opt/commonty-try
upload $work/inside.sh /opt/commonty-try/inside.sh
upload $work/jobs /opt/commonty-try/jobs
upload $work/try.service /etc/systemd/system/commonty-try.service
ln-sf /etc/systemd/system/commonty-try.service /etc/systemd/system/multi-user.target.wants/commonty-try.service
EOF

timeout "${TIMEOUT:-14400}" qemu-system-x86_64 -machine q35,accel=kvm -cpu host -smp "${CPUS:-4}" -m "${MEMORY:-8192}" \
  -nodefaults -display none -no-reboot -serial "file:$work/console.log" \
  -drive "if=virtio,file=$overlay,format=qcow2,discard=unmap" \
  -nic user,model=virtio-net-pci,ipv6=off </dev/null || true
guestfish --ro -a "$overlay" -i download /var/log/commonty-try.log "$work/try.log"
grep -a 'COMMONTY-RESULT\|COMMONTY-DONE' "$work/try.log"
