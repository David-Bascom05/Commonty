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
  makeDesktopItem,
  copyDesktopItems,
  pkg-config,
  openssl,
  tpm2-tss,
  # Dictation types and holds its shortcut through the X libraries it opens at run time (typex)
  libx11,
  libxi,
  libxtst,
  # libudev: security keys over USB HID (app/authn, hidapi)
  udev,
  # Music's player: the sound output (cpal) and the Opus decoder
  alsa-lib,
  libopus,
  # models on this device: the ggml engine's CMake build, and Vulkan for the
  # graphics card (headers and shader compiler; the loader is opened at run time)
  cmake,
  shaderc,
  spirv-headers,
  vulkan-headers,
  vulkan-loader,
  # the small model the AI tests answer with, by hash (core/ai/models.nix)
  fetchurl,
  webkitgtk_4_1,
  libsoup_3,
  gtk3,
  librsvg,
  libayatana-appindicator,
  # Photos' videos in the window: the MP4 and MOV container (good), H.264
  # and HEVC (libav), and their parsers (bad)
  gst_all_1,
  cacert,
  # the check: every crate's tests, and the configuration audit
  runTests ? false,
  # the admin's command, for the sign-in test from end to end
  commonty ? null,
  openssh,
  nodejs,
  # the mail frame in the real window engine, under a virtual screen
  xvfb-run,
  # the walk's video, made at test time (no media file in the repository)
  ffmpeg-headless,
  xdotool,
  dbus,
  # Git: the member's repositories are mirrored by running git
  git,
  # git-remote-commonty, which stock git pushes through in the git test and
  # the walk (tauri/src/gitworld.rs)
  commontyGit ? null,
}:
let
  models = import ../core/ai/models.nix { inherit fetchurl; };
  rust = import ../core/rust.nix { inherit pkgs lib; };
  pure = (rust.workspace { }).workspaceMembers;

  # what draws a STEP file, a program of its own (../core/shapes)
  shapes = pkgs.callPackage ../core/shapes/package.nix { };

  # the workspace, what every app build takes (sources.nix), and the desktop
  # tests' own data
  src = rust.cargoSource (
    import ./sources.nix
    ++ [
      # used folders as releases left them, which a photos test opens
      ./photos/tests/data
      # pages and databases as earlier versions left them, which Pages' tests open
      ./pages/tests
      # data folders of the last releases, which the app's upgrade test opens
      ./device/tests/data
      # the Ente fixtures the Photos import's end-to-end test reads
      ../core/photos/import/tests
      # the ggml engine's C layer and vendored whisper.cpp and llama.cpp, and
      # the tests that run it
      ../core/ai/engine/native
      ../core/ai/engine/vendor
      ../core/ai/engine/tests
      ../core/ai/device/tests
      ../core/ai/faces/tests
      ./ai/tests
    ]
  );
  app = rustPlatform.buildRustPackage {
    pname = "commonty-app";
    version = "0.6.0";
    inherit src;
    cargoLock.lockFile = ../Cargo.lock;
    # optimised, stripped, without the public release's whole-program
    # optimisation (Cargo.toml, profile.quick)
    buildType = "quick";
    buildFeatures = [ "vulkan" ];
    # with the commands Developer settings puts on PATH (docs/design/agent.md),
    # kept in lib/commonty: not on the system's PATH, and not wrapped (the
    # wrapper would wrap bin and libexec), so they are the bytes the app copies
    cargoBuildFlags = [
      "-p"
      "commonty-app"
      "-p"
      "commonty-agent"
      "-p"
      "commonty-git"
    ];
    # the window's crate, the device's and each service's
    cargoTestFlags = [
      "-p"
      "commonty-app"
      "-p"
      "commonty-app-device"
      "-p"
      "commonty-app-org"
      "-p"
      "commonty-app-files"
      "-p"
      "commonty-app-photos"
      "-p"
      "commonty-app-movies"
      "-p"
      "commonty-app-music"
      "-p"
      "commonty-app-pages"
      "-p"
      "commonty-app-projects"
      "-p"
      "commonty-app-people"
      "-p"
      "commonty-app-ai"
      "-p"
      "commonty-app-mail"
      "-p"
      "commonty-app-git"
      "-p"
      "commonty-app-computers"
      "-p"
      "commonty-app-passwords"
      "-p"
      "commonty-app-games"
      "-p"
      "commonty-app-dictation"
      "-p"
      "commonty-app-translate"
      "-p"
      "commonty-app-translation"
      "-p"
      "commonty-app-updater"
    ];
    doCheck = runTests;
    # the updater's HTTP client wants the system's certificates even for the
    # tests' local server
    preCheck = ''
      export COMMONTY_TEST_CHAT_MODEL=${models.chat}
      export COMMONTY_TEST_FACE_FINDER=${models.faceFinder} COMMONTY_TEST_FACE_POINTS=${models.facePoints} COMMONTY_TEST_SFACE=${models.sface}
      export COMMONTY_TEST_TEXT_FINDS=${models.textFinds} COMMONTY_TEST_TEXT_READS=${models.textReads} COMMONTY_TEST_TEXT_LETTERS=${models.textLetters}
      export SSL_CERT_FILE=${cacert}/etc/ssl/certs/ca-bundle.crt
    ''
    + lib.optionalString (commonty != null) ''
      export COMMONTY_CLI=${commonty}/bin/commonty
    ''
    # the inbox test runs the mail Worker beside the app's devices
    + ''
      export NODE=${nodejs}/bin/node COMMONTY_MAIL_WORKER=${../workers/mail}
    ''
    + lib.optionalString (commontyGit != null) ''
      export PATH=${commontyGit}/bin:$PATH
    '';
    # ssh-keygen makes the test's admin key; git, the end-to-end git test's;
    # ffmpeg, the Movies test's silent video
    nativeCheckInputs = [
      openssh
      git
      ffmpeg-headless
    ];
    nativeBuildInputs = [
      pkg-config
      wrapGAppsHook3
      copyDesktopItems
      cmake
      shaderc
    ];
    # CMake is the engine's build tool alone
    dontUseCmakeConfigure = true;
    buildInputs = [
      openssl
      tpm2-tss
      udev
      alsa-lib
      libopus
      spirv-headers
      vulkan-headers
      vulkan-loader
      webkitgtk_4_1
      libsoup_3
      gtk3
      librsvg
      gst_all_1.gstreamer
      gst_all_1.gst-plugins-base
      gst_all_1.gst-plugins-good
      gst_all_1.gst-plugins-bad
      gst_all_1.gst-libav
    ];
    # the launcher's entry and its icons, under the app's own name: an older
    # package's "commonty" icons would hide ones named so
    desktopItems = [
      (makeDesktopItem {
        name = "org.commonty.app";
        desktopName = "Commonty";
        exec = "commonty-app";
        icon = "org.commonty.app";
        startupWMClass = "commonty-app";
      })
    ];
    postInstall = ''
      mkdir -p $out/share/icons
      cp -r app/tauri/icons/linux/hicolor $out/share/icons/
      # Tauri's default icon nowhere in them
      ${pkgs.python3}/bin/python3 -B ${./logo}/scan.py --built $out/share/icons
      mkdir -p $out/lib/commonty
      for c in commonty-cli git-remote-commonty git-lfs-commonty; do
        mv $out/bin/$c $out/lib/commonty/
      done
      cp ${shapes}/bin/commonty-shapes $out/lib/commonty/
    '';
    # the tray icon's library and Vulkan's loader are opened at run time
    # and git after the system's own, for Git
    preFixup = ''
      # Dictation types and holds its shortcut through the X libraries it opens at run time (typex)
      gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator libx11 libxi libxtst vulkan-loader ]})
      gappsWrapperArgs+=(--suffix PATH : ${lib.makeBinPath [ git ]})
    '';
    meta.mainProgram = "commonty-app";
  };
in
if runTests then
  pkgs.linkFarm "commonty-app-tests" [
    {
      name = "core";
      # its configuration test reads these beside the crate
      path =
        ((rust.tested pure.commonty-app-core).override {
          testPreRun = ''
            set -o pipefail
            export COMMONTY_APP_TAURI=${./tauri} COMMONTY_APP_WEB=${./web}
            export COMMONTY_APP_ISOLATION=${./isolation} COMMONTY_FLEET=${../fleet/fleet.json}
          '';
        }).test;
    }
    {
      name = "keystore";
      path = (rust.tested pure.commonty-app-keystore).test;
    }
    {
      name = "backup";
      path = (rust.tested pure.commonty-app-backup).test;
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
        # the person's own folders, as the walk would find them: never touched
        # (the walk moves to folders of its own, tauri/src/headless.rs)
        export HOME=$(mktemp -d)
        export XDG_DATA_HOME=$HOME/real-data XDG_CONFIG_HOME=$HOME/real-config XDG_CACHE_HOME=$HOME/real-cache
        mkdir -p $XDG_DATA_HOME $XDG_CACHE_HOME $XDG_CONFIG_HOME
        # composited, as people's windows are: not, a frame and a pause
        # waited on each other and the window hung (check-native-ui.sh)
        export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
        # no sound: a null audio sink, never a device (or a missing one) to
        # probe. A sound server that is a socket that isn't there: "none" was
        # a host name, looked up in DNS at each first play, and a lost reply
        # held the film at its start 5 s at a time (check-native-ui.sh)
        export PULSE_SERVER=unix:/nonexistent GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX
        export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
        export __EGL_VENDOR_LIBRARY_FILENAMES=${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json
        export LIBGL_DRIVERS_PATH=${pkgs.mesa}/lib/dri LD_LIBRARY_PATH=${pkgs.mesa}/lib
        # GNOME's close-only layout, as a Nix GTK on Ubuntu sees it: the app
        # puts minimize and maximize back (tauri/src/titlebar.rs). From the
        # system's config folders, as the walk's own is fresh
        mkdir -p $HOME/etc/gtk-3.0
        printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > $HOME/etc/gtk-3.0/settings.ini
        export XDG_CONFIG_DIRS=$HOME/etc
        # not on an Xvfb (no display, or one no Xvfb serves): refused, nothing written
        if env -u DISPLAY ${app}/bin/commonty-app --walk 2> refused; then exit 1; fi
        grep -q 'refused' refused
        if DISPLAY=:7 ${app}/bin/commonty-app --frame-test 2> refused; then exit 1; fi
        grep -q 'is not an Xvfb' refused
        # phones' kinds of video for Photos (tests/photos/samples.sh), index
        # first as Photos keeps them
        bash ${../tests/photos/samples.sh} ${ffmpeg-headless}/bin/ffmpeg samples
        ${ffmpeg-headless}/bin/ffmpeg -loglevel error -i samples/pixel-h264.mp4 -c copy -movflags +faststart walk-pixel.mp4
        ${ffmpeg-headless}/bin/ffmpeg -loglevel error -i samples/iphone-hevc.mov -c copy -movflags +faststart walk-iphone.mov
        export WALK_VIDEO=$PWD/walk-pixel.mp4 WALK_VIDEO_HEVC=$PWD/walk-iphone.mov
        # a sound for Files, as long as a song
        ${ffmpeg-headless}/bin/ffmpeg -loglevel error -f lavfi -i sine=frequency=220:duration=240 -c:a aac -b:a 96k -movflags +faststart walk-sound.m4a
        export WALK_SOUND=$PWD/walk-sound.m4a
        # a film as films come, for Movies' player, rewrapped by the ffmpeg on the path
        bash ${../tests/movies/walk-film.sh} ${ffmpeg-headless}/bin/ffmpeg walk-film.mkv
        export WALK_MOVIE=$PWD/walk-film.mkv PATH=${ffmpeg-headless}/bin:$PATH
        # stock git pushes to the walk's repository through git-remote-commonty
        ${lib.optionalString (commontyGit != null) "export PATH=${commontyGit}/bin:$PATH"}
        # Photos' buttons, keys and scroll bar by the X server's own pointer
        export FRAME_TEST_XDOTOOL=${xdotool}/bin/xdotool GDK_CORE_DEVICE_EVENTS=1
        # as few open files as a system may give an app (check-native-ui.sh)
        ulimit -n 1024
        timeout 2500 xvfb-run -a -s "-screen 0 1600x1000x24 -dpi 96" \
          dbus-run-session --config-file=${dbus}/share/dbus-1/session.conf -- \
          ${app}/bin/commonty-app --walk > $out 2> stderr || { cat stderr >&2; exit 1; }
        cat stderr >&2
        # the walk kept to a folder of its own
        grep -q -- '--walk: on Xvfb' stderr
        written=$(find $XDG_DATA_HOME $XDG_CACHE_HOME $XDG_CONFIG_HOME -mindepth 1)
        [ -z "$written" ] || { echo "the walk wrote into the real folders: $written" >&2; exit 1; }
        grep -qF 'title bar: "appmenu:close" set to ":minimize,maximize,close"' stderr
        cat $out
      '';
    }
    {
      # Developer settings from end to end: turned on in the window, stock
      # git and the commonty command through the app, the questions answered
      # in the window, a locked app making a command wait, Stop, the lock
      # (tauri/src/agenttest.rs)
      name = "agent";
      path = pkgs.runCommand "commonty-app-agent" {
        nativeBuildInputs = [ xvfb-run dbus git pkgs.util-linux pkgs.coreutils pkgs.bash ];
      } ''
        export HOME=$(mktemp -d)
        export XDG_DATA_HOME=$HOME/data XDG_CONFIG_HOME=$HOME/config XDG_CACHE_HOME=$HOME/cache
        export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
        export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
        export __EGL_VENDOR_LIBRARY_FILENAMES=${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json
        export LIBGL_DRIVERS_PATH=${pkgs.mesa}/lib/dri LD_LIBRARY_PATH=${pkgs.mesa}/lib
        timeout 900 xvfb-run -a -s "-screen 0 1280x800x24" \
          dbus-run-session --config-file=${dbus}/share/dbus-1/session.conf -- \
          ${app}/bin/commonty-app --agent-test > $out 2> stderr || { cat stderr >&2; exit 1; }
        grep 'agent test:' stderr >&2
        cat $out
      '';
    }
    {
      # every call the window can make, on a locked app (tauri/src/doortest.rs)
      name = "door";
      path = pkgs.runCommand "commonty-app-door" {
        nativeBuildInputs = [ xvfb-run dbus ];
      } ''
        export HOME=$(mktemp -d)
        export XDG_DATA_HOME=$HOME/data XDG_CONFIG_HOME=$HOME/config XDG_CACHE_HOME=$HOME/cache
        export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
        export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
        export __EGL_VENDOR_LIBRARY_FILENAMES=${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json
        export LIBGL_DRIVERS_PATH=${pkgs.mesa}/lib/dri LD_LIBRARY_PATH=${pkgs.mesa}/lib
        timeout 120 xvfb-run -a -s "-screen 0 1280x800x24" \
          dbus-run-session --config-file=${dbus}/share/dbus-1/session.conf -- \
          ${app}/bin/commonty-app --door-test > $out 2> stderr || { cat stderr >&2; exit 1; }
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
