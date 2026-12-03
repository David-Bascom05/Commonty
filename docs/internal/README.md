# Working on the code

- `nix/`: the OS. `os.nix` imports its parts from `modules/`; `box.nix` makes one
  box from the fleet's settings and the box's facts file.
- `cli/`: `commonty`, which the admin runs (`stick`, `probe`, `install`,
  `finish`, `enrol`, `recover`, `secrets`, `manifest`, `approve`), and
  `commonty-agent`, which takes releases on a box. `commonty unlock` runs the
  unlock service.
- `workers/unlock/`: the unlock service, one file on Cloudflare with no
  libraries. `serve.mjs` runs the same code on an ordinary machine for tests.
- `fleet.json`: the fleet's public keys and where its services are.
- `tests/`: virtual machines booted and driven. A test is `<name>.nix`, the
  machines, and `<name>.py`, what happens to them. Those that install a box share
  `lib/installed.nix` and `lib/installed.py`.

## Tests

Run one with `nix build .#checks.x86_64-linux.<name> -L`, or all of them with
`nix flake check -L`.

| Name               | Shows                                         |
|--------------------|-----------------------------------------------|
| `access`           | Who can log in, and what the firewall lets by |
| `install`          | An empty disk becomes a box                   |
| `enrolled`         | A box installed and enrolled, kept for reuse  |
| `unlock`           | Opening the disks, and refusing to            |
| `secrets`          | A box opens its own secrets and no other      |
| `worker`           | The unlock service, with real SSH signatures  |
| `releases-switch`  | Signed releases, and undoing bad ones         |
| `releases-restart` | The same, where a restart is needed           |
| `whole`            | One command, from a stick to a proven box     |
| `sha1`             | A box on a TPM with only SHA-1                |
| `scripts`          | The shell scripts lint                        |
| `arm`              | An ARM box evaluates                          |

The tests that need an enrolled box start from the one `enrolled` leaves, so it
is installed once. Each test takes a few minutes and several gigabytes of memory.

[What is built and proven](status.md)
