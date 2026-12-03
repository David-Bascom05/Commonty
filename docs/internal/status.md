# What is built and proven

The design is in [../design/os.md](../design/os.md).

## Proven on real hardware

One box, `home1` (an Acer laptop with a USB network adapter, SHA-1 boot
measurements only): installed from the installer, Secure Boot with its own keys,
enrolled with the live unlock service by signatures from the offline spare key,
and restarted unattended from both halves.

## Proven in virtual machines

With a software TPM, Secure Boot firmware and the unlock service's own code run
on an ordinary machine:

- Installing from an empty disk, and unlocking unattended after enrolment.
- Staying locked when marked stolen, somewhere new, or in another machine, and
  opening with the typed disk key.
- Refusing unsigned, older and altered releases.
- Rolling back after a failed check, with a switch and with a restart, and from
  releases that never finish booting or cannot unlock.
- A box on a TPM with only SHA-1 measurements.
- A release made by `commonty release`, as flat files holding only what no other
  cache has, taken by a box.
- One command from a booted installer to a box that has restarted by itself and
  is committed, finding the machine by its stick's ticket.

## Deployed

The unlock service is live at `fleet.json`'s `unlockUrl`. It accepts orders signed
by either admin key and refuses others.

## To prove before relying on it

- The rest of the above on real hardware, including typing a disk key at a real
  keyboard and screen.
- A real box with SHA-256 measurements.
- On real hardware: writing a stick with `commonty stick`, finding the machine,
  and the firmware starting the new disk with the stick left in.
- A box with mirrored or RAIDZ disks.
- ARM: a box only has to evaluate so far. Builds without an ARM builder are slow.
- Refusing an update for lack of room, the restart window on a running box, and
  the hardware watchdog.
- Signing with a key held in a laptop's TPM.
- Report storage and mail fit within Cloudflare's free limits.

## Not built yet

- No release is published yet: `home1` does not update itself until one is and
  it has been given the configuration that looks for it.
- Reports and alerts, rollout order between boxes, and the Cloudflare tunnel.
- The graphical installer.
