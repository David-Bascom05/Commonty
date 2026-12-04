# A machine whose TPM keeps only SHA-1 boot measurements, as some older
# firmware leaves it: installed, enrolled and restarted like any other
import subprocess

tpm = installer.state_dir / "installer-swtpm"
tpm.mkdir(parents=True, exist_ok=True)
subprocess.run(
    [str(nix["swtpmSetup"]), "--tpm2", "--tpmstate", str(tpm), "--pcr-banks", "sha1"],
    check=True,
)

worker.start()
worker.wait_for_unit("unlock.service")
worker.wait_for_unit("dnsmasq.service")
ready(laptop, installer)

with subtest("the install sees it has only SHA-1, says so, and records it"):
    installer.fail("test -e /sys/class/tpm/tpm0/pcr-sha256/7")
    install(laptop, installer)
    facts = json.loads(laptop.succeed("cat /tmp/fleet/fleet/boxes/box.json"))
    assert facts["pcrBank"] == "sha1", facts
move_to(installer, box)
first_boot(box)

with subtest("it enrols"):
    box.fail("test -e /sys/class/tpm/tpm0/pcr-sha256/7")
    enrol(laptop, box)

with subtest("and restarts by itself, from both halves"):
    box.shutdown()
    box.start(allow_reboot=True)
    retry(lambda _: "unlock: unlocked (both halves)" in box.get_console_log(), 300)
    box.connect()
    box.wait_for_unit("multi-user.target")
