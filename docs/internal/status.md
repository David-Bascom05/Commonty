# What is built and proven

The design is in [../design/os.md](../design/os.md). Nothing has run on real
hardware yet.

## Proven in virtual machines

With a software TPM, Secure Boot firmware and the unlock service's own code run
on an ordinary machine:

- Installing from an empty disk, and unlocking unattended after enrolment.
- Staying locked when marked stolen, somewhere new, or in another machine, and
  opening with the typed disk key.
- Refusing unsigned, older and altered releases.
- Rolling back after a failed check, with a switch and with a restart, and from
  releases that never finish booting or cannot unlock.

## Deployed

The unlock service is live at `fleet.json`'s `unlockUrl`. It accepts orders signed
by either admin key and refuses others. No box has used it yet.

## To prove before relying on it

- A real box enrolling and unlocking against the live service.
- Everything above on real hardware, including typing a disk key at a real
  keyboard and screen.
- A box with mirrored or RAIDZ disks.
- ARM: a box only has to evaluate so far. Builds without an ARM builder are slow.
- Refusing an update for lack of room, the restart window on a running box, and
  the hardware watchdog.
- Signing with a key held in a laptop's TPM.
- Report storage and mail fit within Cloudflare's free limits.

## Not built yet

- Reports and alerts, rollout order between boxes, and the Cloudflare tunnel.
- The graphical installer.
