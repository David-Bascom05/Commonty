Scripts that measured this repository's CI, as they stood on 27 December 2026.
Paths in them are those of the machine they ran on.

- `jobs.py <run's jobs as JSON>`: minutes a job and its steps
- `prove.py [tests]`: the VM tests' derivations with and without the unread files
- `cover.py`, `cover2.py`: the outside crates the VM tests need, and those main keeps (`tcr.json`: needed, by test)
- `sim2.py`, `plansim.py`: how the VM tests share machines
- `watch.sh <run>`: ends at a run's first red step, or at its end
- `walk.sh`, `sec.py`: a walk here, and its seconds by section
