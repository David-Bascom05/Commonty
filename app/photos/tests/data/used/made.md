# Used folders

`0.N` is a folder someone had used with app-v0.N, read by `src/e2e_used.rs`:
`data` (the app's), `box` (the folder it saved to), `source` (the Takeout
folder it was importing), `expect.json` (what it held), and the admin key and
users log it was made under. They are never rewritten to make the test pass:
the app has to read them.

Each was made by that release's own code. `0.N.rs.txt` is a test appended to
`app/tauri/src/e2e.rs` in a worktree of the tag, run with
`USED_ROOT=/tmp/commonty-used/0.N`, which must be empty: the box's path is kept
in the sealed catalog, so the test puts the folders back there.

    cargo build -p commonty
    USED_ROOT=/tmp/commonty-used/0.N cargo test -p commonty-app --lib write_used_folder

Both hold files on the box, one saved with the box away and one saved while
locked, changed settings, and a photo import not finished: 0.13 lists the six
files still to come; 0.12 keeps no such list, so its folder is one where the
app stopped after four of six, before their album was joined.
