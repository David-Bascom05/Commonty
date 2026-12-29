# What the app's builds take besides the workspace: the window's build script,
# configuration and icons, its pages, guides and isolation frame, fleet.json,
# and what the crates compile in. The desktop (package.nix) and the phone
# (android.nix) both take this list; what only one needs stands beside it there
[
  ./tauri/build.rs
  # the build scripts of the device's and the services' crates (desktop and
  # mobile, the app's version)
  ./device/build.rs
  ./org/build.rs
  ./photos/build.rs
  ./movies/build.rs
  ./mail/build.rs
  ./git/build.rs
  ./computers/build.rs
  ./games/build.rs
  ./nas/build.rs
  ./dictation/build.rs
  # the speech engine's, which builds nothing for a phone
  ../core/ai/engine/build.rs
  ./passwords/build.rs
  ./updater/build.rs
  # the ggml engine's: the workspace names it; no phone build links it
  ../core/ai/engine/build.rs
  ./tauri/tauri.conf.json
  ./tauri/capabilities
  ./tauri/icons
  # the world the Map draws with no planet on the fleet (photos/map/VENDOR)
  ./photos/map
  ./web
  # the guides the window shows (tauri/build.rs copies them in)
  ../docs/guide
  ./isolation
  ../fleet/fleet.json
  # the export renderer's font, compiled in (photos-render text.rs)
  ../core/photos/render/fonts
  # the PDF library's stand-in fonts, compiled in (core/pdf fonts.rs)
  ../core/pdf/fonts
  # Passwords' two sign-in pages, compiled in (core/passwords api.rs)
  ../core/passwords/pages
  # the made-up 1Password export the window walk brings in (walk_passwords.rs)
  ../core/passwords/tests/1password
  # the translator's list of model files, compiled in (core/translate pack.rs)
  ../core/translate/pack
  # named by the storage crate's manifest, so cargo wants the file
  ../core/storage/store/tests/scale_pins.rs
  # QR codes by other programs, read by Passwords' tests
  ../core/passwords/tests/qr
]
