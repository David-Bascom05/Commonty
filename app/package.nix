# The app for Linux. Other systems are built on GitHub's runners
# (.github/workflows/app.yml). `core` and `keystore` build per crate through
# crate2nix like the rest of the workspace (core/rust.nix). The window's crate builds
# with Cargo in one derivation: Tauri's build scripts hand each other paths
# inside their own build folders, which per-crate builds do not keep.
{
  lib,
  pkgs,
  rustPlatform,
  wrapGAppsHook3,
  pkg-config,
  openssl,
  tpm2-tss,
  # libudev: security keys over USB HID (app/authn, hidapi)
  udev,
  webkitgtk_4_1,
  libsoup_3,
  gtk3,
  librsvg,
  libayatana-appindicator,
  cacert,
  # the check: every crate's tests, and the configuration audit
  runTests ? false,
  # the admin's command, for the sign-in test from end to end
  commonty ? null,
  openssh,
  nodejs,
  # the mail frame in the real window engine, under a virtual screen
  xvfb-run,
  xdotool,
  dbus,
}:
let
  rust = import ../core/rust.nix { inherit pkgs lib; };
  crate =
    dir:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions [
        (dir + "/Cargo.toml")
        (dir + "/src")
      ];
    };
  pure =
    (import ../Cargo.nix {
      inherit pkgs;
      defaultCrateOverrides = pkgs.defaultCrateOverrides // {
        commonty-app-core = _: { src = crate ./core; };
        commonty-app-keystore = _: { src = crate ./keystore; };
        tss-esapi-sys = _: {
          nativeBuildInputs = [ pkg-config ];
          buildInputs = [ tpm2-tss ];
        };
      };
    }).workspaceMembers;

  # the workspace, the window's build script, configuration and icons, its
  # pages and isolation frame, and fleet.json
  src = rust.cargoSource [
    ./tauri/build.rs
    ./tauri/tauri.conf.json
    ./tauri/capabilities
    ./tauri/icons
    ./web
    ./isolation
    ../fleet/fleet.json
  ];
  app = rustPlatform.buildRustPackage {
    pname = "commonty-app";
    version = "0.2.0";
    inherit src;
    cargoLock.lockFile = ../Cargo.lock;
    # lto, one codegen unit, stripped
    buildType = "app";
    cargoBuildFlags = [
      "-p"
      "commonty-app"
    ];
    cargoTestFlags = [
      "-p"
      "commonty-app"
    ];
    doCheck = runTests;
    # the updater's HTTP client wants the system's certificates even for the
    # tests' local server
    preCheck = ''
      export SSL_CERT_FILE=${cacert}/etc/ssl/certs/ca-bundle.crt
    ''
    + lib.optionalString (commonty != null) ''
      export COMMONTY_CLI=${commonty}/bin/commonty
    ''
    # the inbox test runs the mail Worker beside the app's devices
    + ''
      export NODE=${nodejs}/bin/node COMMONTY_MAIL_WORKER=${../workers/mail}
    '';
    # ssh-keygen makes the test's admin key
    nativeCheckInputs = [ openssh ];
    nativeBuildInputs = [
      pkg-config
      wrapGAppsHook3
    ];
    buildInputs = [
      openssl
      tpm2-tss
      udev
      webkitgtk_4_1
      libsoup_3
      gtk3
      librsvg
    ];
    # the tray icon's library is opened at run time
    preFixup = ''
      gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator ]})
    '';
    meta.mainProgram = "commonty-app";
  };
in
if runTests then
  pkgs.linkFarm "commonty-app-tests" [
    {
      name = "core";
      path = (rust.tested pure.commonty-app-core).test;
    }
    {
      name = "keystore";
      path = (rust.tested pure.commonty-app-keystore).test;
    }
    {
      name = "window";
      path = app;
    }
    {
      # hostile HTML in the window's sandboxed mail frame: no script runs,
      # nothing remote is asked for, clicked links go nowhere (tauri/src/frametest.rs)
      name = "mail-frame";
      path = pkgs.runCommand "commonty-app-mail-frame" { nativeBuildInputs = [ xvfb-run dbus ]; } ''
        export HOME=$(mktemp -d)
        export XDG_DATA_HOME=$HOME/data XDG_CONFIG_HOME=$HOME/config XDG_CACHE_HOME=$HOME/cache
        # the build sandbox has no user namespaces for WebKit's own sandbox,
        # and no GPU
        export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
        export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
        # Mesa's EGL in software: there is no /run/opengl-driver in the build
        export __EGL_VENDOR_LIBRARY_FILENAMES=${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json
        export LIBGL_DRIVERS_PATH=${pkgs.mesa}/lib/dri LD_LIBRARY_PATH=${pkgs.mesa}/lib
        export FRAME_TEST_XDOTOOL=${xdotool}/bin/xdotool
        # GTK takes xdotool's pointer only as core events
        export GDK_CORE_DEVICE_EVENTS=1
        timeout 300 xvfb-run -a -s "-screen 0 1280x800x24" \
          dbus-run-session --config-file=${dbus}/share/dbus-1/session.conf -- \
          ${app}/bin/commonty-app --frame-test > $out
        cat $out
      '';
    }
    {
      # the page walked through its main screens in the real window engine, at
      # desktop size and phone width: each shows what it should, and nothing
      # goes wrong in the page (tauri/src/walk.rs)
      name = "walk";
      path = pkgs.runCommand "commonty-app-walk" { nativeBuildInputs = [ xvfb-run dbus ]; } ''
        export HOME=$(mktemp -d)
        export XDG_DATA_HOME=$HOME/data XDG_CONFIG_HOME=$HOME/config XDG_CACHE_HOME=$HOME/cache
        export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
        export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
        export __EGL_VENDOR_LIBRARY_FILENAMES=${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json
        export LIBGL_DRIVERS_PATH=${pkgs.mesa}/lib/dri LD_LIBRARY_PATH=${pkgs.mesa}/lib
        # GNOME's close-only layout, as a Nix GTK on Ubuntu sees it: the app
        # puts minimize and maximize back (tauri/src/titlebar.rs)
        mkdir -p $XDG_CONFIG_HOME/gtk-3.0
        printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > $XDG_CONFIG_HOME/gtk-3.0/settings.ini
        timeout 400 xvfb-run -a -s "-screen 0 1400x900x24" \
          dbus-run-session --config-file=${dbus}/share/dbus-1/session.conf -- \
          ${app}/bin/commonty-app --walk > $out 2> stderr || { cat stderr >&2; exit 1; }
        cat stderr >&2
        grep -qF 'title bar: "appmenu:close" set to ":minimize,maximize,close"' stderr
        cat $out
      '';
    }
    {
      name = "audit";
      path = pkgs.runCommand "commonty-app-audit" { } ''
        ${app}/bin/commonty-app --audit > $out
      '';
    }
  ]
else
  app
