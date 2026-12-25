# Saving an enrolled box, and starting a test from one (tests/enrolled.py)
import pathlib

DISKS = ["empty0.qcow2", "empty1.qcow2", "box-efi-vars.fd"]


def copy_files(source, target, names):
    """copied as new files: what comes from the store cannot be written to"""
    target.mkdir(parents=True, exist_ok=True)
    for name in names:
        shutil.copyfile(source / name, target / name)


def save(box, out):
    """the machine as it is when off: disks, firmware settings and TPM"""
    out = pathlib.Path(out)
    copy_files(box.state_dir, out, DISKS)
    tpm = box.state_dir / "box-swtpm"
    kept = [f.name for f in tpm.iterdir() if f.is_file() and f.name.startswith("tpm2")]
    assert kept, list(tpm.iterdir())
    copy_files(tpm, out / "box-swtpm", kept)


def restore(box, worker, laptop, boot=False):
    """the enrolled box, the unlock service that knows it, and the admin's
    files; `boot`: the box starts with the others, and asks until the service is up"""
    saved = pathlib.Path(str(nix["fixture"]))
    copy_files(saved, box.state_dir, DISKS)
    names = [f.name for f in (saved / "box-swtpm").iterdir()]
    copy_files(saved / "box-swtpm", box.state_dir / "box-swtpm", names)
    worker.start()
    laptop.start()
    if boot:
        box.start(allow_reboot=True)
    else:
        worker.wait_for_unit("unlock.service")
    worker.wait_for_unit("dnsmasq.service")
    worker.copy_from_host(str(saved / "state.json"), "/var/lib/unlock/state.json")
    worker.succeed("systemctl restart unlock.service")
    worker.wait_for_open_port(8000)
    laptop.wait_for_unit("multi-user.target")
    laptop.copy_from_host(str(saved / "fleet.tar"), "/tmp/fleet.tar")
    laptop.succeed("tar -xf /tmp/fleet.tar -C /tmp")
