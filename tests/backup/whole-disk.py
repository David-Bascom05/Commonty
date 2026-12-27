import shutil
from shlex import quote

SOURCE = "/dev/disk/by-id/virtio-source"
TARGET = "/dev/disk/by-id/virtio-target"
PASSPHRASE = quote(nix["passphrase"])

maker.start()
maker.wait_for_unit("multi-user.target")
maker.succeed("mkdir /mnt")


def real(disk):
    """the kernel's own name for it, which sysfs and partitions go by"""
    return maker.succeed(f"readlink -f {disk}").strip()


source, target = real(SOURCE), real(TARGET)


def busy(disk):
    said = maker.succeed(f"commonty-backup-disk busy {disk}").strip()
    assert said == "free" or "is in use" in said, said
    return said != "free"


with subtest("a disk with anything in use on it is not opened to be written"):
    assert not busy(target)
    maker.succeed(
        f"printf 'label: gpt\\nsize=128MiB\\nsize=128MiB\\n' | sfdisk -q {target}",
        "udevadm settle",
        f"mkfs.ext4 -q {target}1 && mount {target}1 /mnt",
    )
    assert busy(target) and busy(target + "1") and not busy(target + "2")
    maker.succeed("umount /mnt")
    assert not busy(target)

    maker.succeed(f"mkswap {target}2 && swapon {target}2")
    assert busy(target)
    maker.succeed(f"swapoff {target}2")
    assert not busy(target)

    maker.succeed(
        f"printf %s {PASSPHRASE} | cryptsetup luksFormat -q --pbkdf-memory 32768 --pbkdf-force-iterations 4 --key-file=- {target}2",
        f"printf %s {PASSPHRASE} | cryptsetup open --key-file=- {target}2 opened",
    )
    assert busy(target)
    maker.succeed("cryptsetup close opened")
    assert not busy(target)

    maker.succeed(f"wipefs -aq {target}2 && vgcreate -y other {target}2 && lvcreate -y -n v -L 64M other")
    assert busy(target)
    maker.succeed("vgchange -an other")
    assert not busy(target)

with subtest("nothing on it can be mounted or opened while it is held"):
    maker.succeed(
        "mkfifo /run/end",
        f'systemd-run --unit hold sh -c "exec $(command -v commonty-backup-disk) hold {target} < /run/end"',
        # opened, and so the holder goes on; it ends when this one does
        'systemd-run --unit keep sh -c "exec $(command -v sleep) infinity > /run/end"',
    )
    maker.wait_until_succeeds("journalctl -u hold | grep -q held", timeout=60)
    maker.fail(f"mount {target}1 /mnt")
    maker.fail("vgchange -ay other && test -e /dev/other/v")
    maker.succeed("systemctl stop keep")
    maker.wait_until_fails("systemctl is-active hold", timeout=60)
    maker.succeed(f"mount {target}1 /mnt", "umount /mnt")

with subtest("a small system that starts by UEFI"):
    maker.succeed(
        "printf 'label: gpt\\nsize=160MiB, type=uefi\\nsize=256MiB, type=linux\\nsize=128MiB, type=lvm\\n'"
        f" | sfdisk -q {source}",
        "udevadm settle",
        f"mkfs.vfat -F 32 {source}1 && mount -t vfat {source}1 /mnt",
        "mkdir -p /mnt/EFI/BOOT /mnt/loader/entries",
        f"cp -L /etc/made/loader.efi /mnt/EFI/BOOT/{nix['fallback']}",
        "cp -L /etc/made/kernel /etc/made/initrd /mnt/",
        "printf 'timeout 0\\ndefault made\\n' > /mnt/loader/loader.conf",
        "printf 'title made\\nlinux /kernel\\ninitrd /initrd\\noptions console=ttyS0 panic=1\\n'"
        " > /mnt/loader/entries/made.conf",
        "umount /mnt",
    )
    maker.succeed(
        f"printf %s {PASSPHRASE} | cryptsetup luksFormat -q --pbkdf-memory 32768 --pbkdf-force-iterations 4 --key-file=- {source}2",
        f"printf %s {PASSPHRASE} | cryptsetup open --key-file=- {source}2 system",
        "mkfs.ext4 -q /dev/mapper/system && mount /dev/mapper/system /mnt",
        "mkdir -p /mnt/bin /mnt/dev && cp -L /etc/made/busybox /mnt/bin/busybox",
        "head -c 60M /dev/urandom > /mnt/data && (cd /mnt && sha256sum data > sum)",
    )
    init = (
        "#!/bin/busybox sh\n"
        "/bin/busybox sha256sum -c /sum > /dev/console 2>&1\n"
        "echo 'the restored system has started' > /dev/console\n"
        "while :; do /bin/busybox sleep 60; done\n"
    )
    maker.succeed(
        f"printf %s {quote(init)} > /mnt/bin/init && chmod +x /mnt/bin/init",
        "umount /mnt",
        f"vgcreate -y made {source}3 && lvcreate -y -n data -L 64M made",
        "mkfs.ext4 -q /dev/made/data && mount /dev/made/data /mnt",
        "echo 'kept on LVM' > /mnt/word && umount /mnt",
        "vgchange -an made && sync",
    )

with subtest("it is saved and put back onto a larger, used disk"):
    maker.succeed(f"wipefs -aq {target}2 {target}1 {target}; tr '\\0' '\\356' < /dev/zero | dd of={target} bs=1M || true")
    copy = f"commonty-backup-disk copy {source} {target} {PASSPHRASE} 2>&1"
    # the encrypted partition is still open, and could be written to
    assert "is in use" in maker.fail(copy)
    maker.succeed("cryptsetup close system")
    # the disk it comes from stays attached: its encrypted partition has the
    # same UUID as the one that is written
    before = maker.succeed(f"sha256sum < {source}")
    said = maker.succeed(copy, timeout=600)
    print(said)
    assert maker.succeed(f"sha256sum < {source}") == before
    assert "opened: true" in said and "holds all of the disk" in said
    # what it opened on the way is closed again
    maker.succeed("test -z \"$(losetup --list --noheadings)\"", "! ls /dev/mapper | grep commonty")
    # let go, the disk is this system's to look at, and LVM opens what it finds
    maker.succeed("udevadm settle")
    maker.execute("vgchange -an made")

with subtest("the disk that was put back starts by itself"):
    maker.shutdown()
    shutil.copy(maker.state_dir / "empty1.qcow2", restored.state_dir / "empty0.qcow2")
    restored.start()
    restored.wait_for_console_text("volume: kept on LVM")
    restored.wait_for_console_text("data: OK")
    restored.wait_for_console_text("the restored system has started")
    restored.crash()
