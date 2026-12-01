# Working on the code

- `nix/`: the OS. `os.nix` imports its parts from `modules/`; `box.nix` makes one
  box from the fleet's settings and the box's facts file.
- `cli/`: `commonty`, which the admin runs (`probe`, `install`, `enrol`,
  `recover`, `secrets`, `manifest`, `approve`), and `commonty-agent`, which takes
  releases on a box. `commonty unlock` runs the unlock service.
- `workers/unlock/`: the unlock service, one file on Cloudflare with no
  libraries. `serve.mjs` runs the same code on an ordinary machine for tests.
- `fleet.json`: the fleet's public keys and where its services are.
- `tests/`: virtual machines booted and driven. A test is `<name>.nix`, the
  machines, and `<name>.py`, what happens to them. Those that install a box share
  `lib/installed.nix` and `lib/installed.py`.

## Tests

Run one with `nix build .#checks.x86_64-linux.<name> -L`, or all of them with
`nix flake check -L`.

| Name       | Shows                                          |
|------------|------------------------------------------------|
| `access`   | Who can log in, and what the firewall lets by  |
| `install`  | An empty disk becomes a box                    |
| `unlock`   | Opening the disks, and refusing to             |
| `secrets`  | A box opens its own secrets and no other       |
| `worker`   | The unlock service, with real SSH signatures   |
| `releases` | Signed releases, and going back from bad ones  |
| `scripts`  | The shell scripts lint                         |
| `arm`      | An ARM box evaluates                           |

The tests that install a box take several minutes and about 8 GB of memory each.

[What is built and proven](status.md)
