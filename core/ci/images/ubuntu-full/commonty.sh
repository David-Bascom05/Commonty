#!/bin/bash
# The last stage, ours: GitHub's finished image made a Commonty runner guest.
# The executor's guest side (and the engine and git it runs) come in as
# their Nix closure; Ubuntu's systemd starts it on boot like any service.
# Afterwards nothing of the build stays: not the provisioning unit, not
# Packer's user, not the build's CA.
set -euxo pipefail
P=/run/commonty-payload

curl -fsS http://closure.image-build.commonty.org/closure.tar | tar -x -C /
install -d -m755 /etc/commonty-ci
install -m644 $P/guest.json /etc/commonty-ci/guest.json
install -D -m755 $P/engine-as-runner /usr/local/libexec/commonty-engine-as-runner

# the build's users go first (Packer's took uid 1001; cloud-init made
# its default `ubuntu`), then GitHub's runner user: uid 1001, passwordless
# sudo, docker
userdel -r packer 2>/dev/null || userdel packer
userdel -r ubuntu 2>/dev/null || true
rm -f /etc/sudoers.d/90-commonty-packer /etc/sudoers.d/90-cloud-init-users
useradd -m -u 1001 -s /bin/bash -G adm,users,systemd-journal,docker runner
echo 'runner ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/runner
chmod 440 /etc/sudoers.d/runner

# the job's request comes through fw_cfg on QEMU: its driver, from the
# kernel's extra modules, for the kernel the image boots. On Cloud Hypervisor
# it is on a disk, and the result leaves over vsock
kernel=$(cat $P/kernel)
[ -d /lib/modules/$kernel ] || { echo "the image's kernel is not $kernel"; exit 1; }
install -D -m644 -t /lib/modules/$kernel/kernel/drivers/firmware $P/modules/*
depmod $kernel
printf 'qemu_fw_cfg\nvmw_vsock_virtio_transport\n' > /etc/modules-load.d/commonty-ci.conf

# a job's disk is larger than the image: the root grows to it at boot
cat > /etc/systemd/system/commonty-growroot.service <<'EOF'
[Unit]
Description=Grow the root file system to the job's disk
After=local-fs.target systemd-tmpfiles-setup.service
Before=commonty-ci-guest.service
[Service]
Type=oneshot
ExecStart=/bin/sh -c 'growpart /dev/vda 1 || true; resize2fs "$(findmnt -no SOURCE /)"'
[Install]
WantedBy=multi-user.target
EOF

cat > /etc/systemd/system/commonty-ci-guest.service <<EOF
[Unit]
Description=Commonty CI job
After=local-fs.target network-online.target docker.service commonty-growroot.service systemd-udev-settle.service
Wants=network-online.target systemd-udev-settle.service
# booted by the executor only: the job's request comes in on a disk (Cloud
# Hypervisor; its name is there once udev has settled) or through fw_cfg (QEMU)
ConditionPathExists=|/dev/disk/by-id/virtio-cmtci-request
ConditionPathExists=|/sys/firmware/qemu_fw_cfg/by_name/opt/commonty/ci-request/raw
[Service]
Type=oneshot
ExecStart=$(jq -r .exporter $P/guest.json) guest
ExecStopPost=/usr/bin/systemctl poweroff --force
UMask=0077
StandardOutput=journal
[Install]
WantedBy=multi-user.target
EOF
systemctl enable commonty-growroot.service commonty-ci-guest.service

# no cloud provider: cloud-init would only look for one at every boot
touch /etc/cloud/cloud-init.disabled

# the build's own leftovers
systemctl disable commonty-provision.service
rm -f /etc/systemd/system/commonty-provision.service
rm -rf /var/lib/cloud/instances /var/lib/cloud/instance /var/lib/cloud/data
rm -f /etc/ssh/ssh_host_*
truncate -s 0 /etc/machine-id
rm -f /var/lib/dbus/machine-id && ln -s /etc/machine-id /var/lib/dbus/machine-id
find /var/log -type f -exec truncate -s 0 {} +
rm -rf /tmp/* /var/tmp/* /root/.cache
