# Update rehearsal (WIP, not for main)

Two versions of the tree on one machine, with made-up accounts: the app's test
binary drives devices (`reh.rs`), local mail, storage and users services, three
box programs. Put worktrees `old/` and `new/` beside these files, copy `reh.rs`
to `app/tauri/src/` and `reh_users.rs` to `core/accounts/worker/examples/`,
apply `harness.patch` (test-only changes, never to be merged), then
`build.sh old`, `build.sh new`, and `python3 w1.py` (orders), `w2.py` (other
orders), `w3.py new old old` (repair), `w4.py` (mail, attachment, public bucket).
Needs libfaketime, iptables for the device that is away (group 4242), ffmpeg
pictures `media/p1.jpg` to `p6.jpg`. Block the live host names in /etc/hosts
first. Boxes must be restarted after the test clock jumps (`jump()`).
