from shlex import quote

machine.wait_for_unit("multi-user.target")
SOURCE, TARGET = [machine.succeed(f"readlink -f /dev/disk/by-id/virtio-{s}").strip() for s in ["source", "target"]]
PASSPHRASE = quote("made up")
OPEN = f"printf %s {PASSPHRASE} | cryptsetup open --key-file=-"
KINDS = ["fat", "xfs", "btrfs", "ext4"]

machine.succeed(
    "printf 'label: gpt\\nsize=64MiB, type=uefi\\nsize=320MiB\\nsize=200MiB\\nsize=240MiB\\nsize=64MiB, type=swap\\n'"
    f" | sfdisk -q {SOURCE}",
    "udevadm settle",
    f"mkfs.vfat {SOURCE}1 && mkfs.xfs -q {SOURCE}2 && mkfs.btrfs -q {SOURCE}3",
    f"printf %s {PASSPHRASE} | cryptsetup luksFormat -q --pbkdf-memory 32768 --pbkdf-force-iterations 4 --key-file=- {SOURCE}4",
    f"{OPEN} {SOURCE}4 opened",
    "vgcreate -y vg /dev/mapper/opened && lvcreate -y -n v -l 100%FREE vg && mkfs.ext4 -q /dev/vg/v",
    f"mkswap {SOURCE}5 && swapon {SOURCE}5",
    "mkdir -p " + " ".join(f"/f/{k}" for k in KINDS),
    f"mount -t vfat {SOURCE}1 /f/fat && mount {SOURCE}2 /f/xfs && mount {SOURCE}3 /f/btrfs && mount /dev/vg/v /f/ext4",
    "for k in " + " ".join(KINDS) + "; do head -c 12M /dev/urandom > /f/$k/big; (cd /f/$k; sha256sum big > big.sum); done",
    "sync",
)

# On each but the boot partition: a number written to one file and then to
# another, each on the disk before the next, with other files coming and going.
# At any one moment the second number is the first or the one before
WRITER = """
cd /f/$1; i=0; long=0; before=$(date +%s%N)
while test -e /run/go; do
  i=$((i+1))
  # written over, never emptied first: a copy of any moment has a number in each
  printf %09d $i 1<> a; sync a; printf %09d $i 1<> b; sync b
  head -c 60000 /dev/urandom > f$((i%40)); rm -f f$(((i+9)%40))
  now=$(date +%s%N); gap=$(((now-before)/1000000)); before=$now
  test $gap -gt $long && long=$gap
  echo $i $long > /run/new-$1; mv /run/new-$1 /run/told-$1
done
"""
machine.succeed("touch /run/go", f"printf %s {quote(WRITER)} > /run/writer")
for k in KINDS[1:]:
    machine.succeed(f"systemd-run --unit writer-{k} bash -c \"PATH=$PATH exec bash /run/writer {k}\"")
for k in KINDS[1:]:
    machine.wait_until_succeeds(f"test -s /run/told-{k}", timeout=60)


def told():
    return {k: [int(n) for n in machine.succeed(f"cat /run/told-{k}").split()] for k in KINDS[1:]}


with subtest("a disk is saved while it is written to"):
    before = told()
    said = machine.succeed(f"commonty-backup-disk copy-running {SOURCE} {TARGET} {PASSPHRASE} 2>&1", timeout=700)
    print(said)
    after = told()
    print(before, after)
    assert "opened: true" in said
    for k in KINDS[1:]:
        assert after[k][0] > before[k][0] + 3, "it was written to all the while"
        # in milliseconds: nobody waited longer than a freeze may last
        assert after[k][1] < 11000, after
    # nothing is left of it
    machine.succeed("! ls /sys/kernel/tracing/instances | grep commonty", "! pgrep commonty-thaw")

with subtest("it was in order at that moment"):
    machine.succeed("rm /run/go", "sleep 2")
    machine.wait_until_fails("systemctl is-active 'writer-*'", timeout=60)
    machine.succeed(
        f"swapoff {SOURCE}5",
        "umount /f/*",
        "vgchange -an vg && cryptsetup close opened",
        # the copy has the same ids: only one of the two may be there
        f"echo 1 > /sys/block/{SOURCE.removeprefix('/dev/')}/device/../remove",
        "udevadm settle",
        f"blockdev --rereadpt {TARGET}; udevadm settle",
        f"{OPEN} {TARGET}4 opened",
        "udevadm settle; vgchange -ay vg",
        # each by its own check, as after a power cut: its journal first
        f"mount {TARGET}2 /f/xfs && umount /f/xfs && xfs_repair -n {TARGET}2",
        f"btrfs check {TARGET}3",
        "e2fsck -fn /dev/vg/v",
        f"mount -t vfat {TARGET}1 /f/fat && mount {TARGET}2 /f/xfs && mount {TARGET}3 /f/btrfs && mount /dev/vg/v /f/ext4",
    )
    # of the boot partition only that it was mounted
    said = machine.succeed(f"umount /f/fat; fsck.vfat -n {TARGET}1 || true; mount -t vfat {TARGET}1 /f/fat")
    known = ("fsck.fat ", "Dirty bit is set", " Automatically removing dirty bit", "Leaving filesystem unchanged", f"{TARGET}1: ")
    assert all(line.startswith(known) for line in said.splitlines() if line.strip()), said
    for k in KINDS:
        machine.succeed(f"cd /f/{k} && sha256sum -c big.sum")
    for k in KINDS[1:]:
        a, b = [int(machine.succeed(f"cat /f/{k}/{f}")) for f in "ab"]
        print(k, before[k][0], a, b, after[k][0])
        assert b in (a, a - 1) and before[k][0] <= a <= after[k][0], (k, a, b)
