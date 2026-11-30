# Commonty

NixOS for the boxes that run a household's services.

- `docs/design/`: what we are building and why.
- `nix/`: the OS.
- `tests/`: virtual machines booted and driven.

Run one test with `nix build .#checks.x86_64-linux.<name> -L`, or all of them
with `nix flake check -L`.

Licensed under the GNU AGPL, version 3 or later.
