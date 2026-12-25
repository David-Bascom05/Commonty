# The released app, for `../older_app.rs`

`older_app.rs` here is a small program over the released app's own code: its
device, with every service it registers. Built from app-v0.14 (302794400):

    git worktree add --detach ../app-v0.14 302794400
    cd ../app-v0.14
    mkdir -p app/tauri/examples
    cp <this folder>/older_app.rs app/tauri/examples/
    # in app/tauri/Cargo.toml, under [dev-dependencies]:
    #   commonty-app-device = { path = "../device", features = ["testing"] }
    #   commonty-storage-core = { path = "../../core/storage/core" }
    cargo build -p commonty-app --example older_app

Then, in this repository:

    COMMONTY_OLDER_APP=../app-v0.14/target/debug/examples/older_app \
      cargo test -p commonty-music-store --test older_app -- --ignored --nocapture
