# Unfinished: not to land

#1551 is the rebuild that lands. This branch is another version of it, kept for its VM test.

- `tests/games/games-rebuild-vm.{nix,py}`: beyond #1551's test, it kills the service and the VM before each program a rebuild runs and after the last one, and fills the disk while the new system disk is made.
- It evaluated and type-checked; it has never been run in a VM. Its stand-in game was carried from the real 0.48 runner to this one outside a VM.
- To use it on #1551: that one writes the record before the start and keeps the new system when it does not start, so the generation expected after a late cut differs. Its verb is `{"do":"rebuild"}` without `again`.
- `core/compute/box/src/host.rs` here writes the record after the start instead, and goes back to the old system when the new one does not start.
