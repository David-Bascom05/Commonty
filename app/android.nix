# The app for Android (docs/design/app.md): the window's crate built for the
# phone with the Rust project's own toolchain and the NDK, then put in an APK
# by Gradle from app/android, offline, every Maven file pinned in
# app/android/deps.json. The APK is unsigned: it is signed offline with the
# release key (docs/internal/releases.md). `check` is the same release build,
# debuggable and signed with a key made for the build, for the emulator test
# (tests/android).
#
# After changing app/android's dependencies, from the repository's root:
#   $(nix build --no-link --print-out-paths --impure --expr \
#     '(builtins.getFlake "path:'$PWD'").packages.x86_64-linux.android-deps-update')
{
  lib,
  pkgs,
}:
let
  # nixpkgs with the Android SDK's license accepted: its parts are unfree
  apkgs = import pkgs.path {
    inherit (pkgs.stdenv.hostPlatform) system;
    config = {
      allowUnfree = true;
      android_sdk.accept_license = true;
    };
  };
  ndkVersion = "28.2.13676358";
  buildTools = "35.0.0";
  compose =
    extra:
    (apkgs.androidenv.composeAndroidPackages (
      {
        platformVersions = [ "36" ];
        buildToolsVersions = [ buildTools ];
        includeNDK = true;
        ndkVersions = [ ndkVersion ];
        includeCmake = false;
      }
      // extra
    )).androidsdk;
  sdk = compose { };
  sdkRoot = "${sdk}/libexec/android-sdk";
  ndk = "${sdkRoot}/ndk/${ndkVersion}";

  # Every Maven file by its hash. Maven Central turns a run away that asks for
  # many (429); Google's copy of it is asked then
  central = "https://repo.maven.apache.org/maven2/";
  mavenFiles = gradle.fetchDeps.override {
    mitm-cache = pkgs.mitm-cache // {
      fetch = pkgs.mitm-cache.fetch.override {
        fetchurl =
          { url, hash }:
          pkgs.fetchurl {
            inherit hash;
            urls = [
              url
            ]
            ++ lib.optional (lib.hasPrefix central url) (
              "https://maven-central.storage-download.googleapis.com/maven2/" + lib.removePrefix central url
            );
          };
      };
    };
  };

  # Rust as the Rust project ships it, with the standard library for the
  # phones', the TVs' and the emulator's processors: nixpkgs' rustc has no
  # Android std
  rustVersion = "1.95.0";
  component =
    name: target: hash:
    pkgs.fetchurl {
      url = "https://static.rust-lang.org/dist/${name}-${rustVersion}-${target}.tar.xz";
      inherit hash;
    };
  rust = pkgs.stdenv.mkDerivation {
    pname = "rust-android";
    version = rustVersion;
    srcs = [
      (component "rustc" "x86_64-unknown-linux-gnu" "sha256-hCaj0XClh59WgvX73QJKF3mzlR57q6aFry1twypt/BU=")
      (component "cargo" "x86_64-unknown-linux-gnu" "sha256-507dLPfQ8fE4O08A65DIQ3ULxInizPchTmR2Z4qQdCU=")
      (component "clippy" "x86_64-unknown-linux-gnu" "sha256-rHebyYOd1HGAgGsTPk4lY8SjRxYoTNW4/t6O8on0Uso=")
      (component "rust-std" "x86_64-unknown-linux-gnu" "sha256-BH6nCYgD01APoQcunO5Tkml+IVJVWeRFgSiiv4dKo4I=")
      (component "rust-std" "aarch64-linux-android" "sha256-3l6PpdlVgJiR7qd2goEfyQvnBfeIg72UBx6Y9ac40Fs=")
      (component "rust-std" "armv7-linux-androideabi" "sha256-YeleFEmGxS/5+i/jwkmmiyvyaK2you64HYDBgOQwJ/E=")
      (component "rust-std" "x86_64-linux-android" "sha256-d7jivkpueEpjzXfelEhkyARN301cfVb2Y62oo4qDGcQ=")
    ];
    sourceRoot = ".";
    nativeBuildInputs = [ pkgs.autoPatchelfHook ];
    buildInputs = [
      pkgs.zlib
      pkgs.stdenv.cc.cc.lib
    ];
    dontConfigure = true;
    dontBuild = true;
    dontStrip = true;
    # only the compiler's own programs and libraries run here; the Android
    # libraries are linked into the phone's, never loaded on this machine
    dontAutoPatchelf = true;
    installPhase = ''
      for d in */; do
        bash "$d/install.sh" --prefix=$out --disable-ldconfig > /dev/null
      done
      addAutoPatchelfSearchPath $out/lib ${pkgs.zlib}/lib ${pkgs.stdenv.cc.cc.lib}/lib
      autoPatchelf -- $out/bin $out/lib/*.so* $out/libexec $out/lib/rustlib/x86_64-unknown-linux-gnu/bin
    '';
  };

  # tauri.conf.json's 0.N.0, and a version code Android compares: 0.5.0 is 5000
  version = (lib.importJSON ./tauri/tauri.conf.json).version;
  versionCode =
    let
      p = map lib.toInt (lib.splitString "." version);
    in
    toString ((builtins.elemAt p 0) * 1000000 + (builtins.elemAt p 1) * 1000 + (builtins.elemAt p 2));

  rustPkgs = import ../core/rust.nix { inherit pkgs lib; };
  # the workspace and what every app build takes (sources.nix), as the Linux app's
  src = rustPkgs.cargoSource (import ./sources.nix ++ engine);
  # the ggml engine's C layer and the ggml it is built on
  engine = [
    ../core/ai/engine/native
    ../core/ai/engine/vendor
  ];
  cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ../Cargo.lock; };

  # the crates whose Android code goes into the APK: Gradle's project name,
  # the crate, and its Android folder
  lock = (builtins.fromTOML (builtins.readFile ../Cargo.lock)).package;
  vendored =
    crate:
    let
      found = builtins.filter (p: p.name == crate) lock;
    in
    assert lib.length found == 1;
    "${cargoDeps}/${crate}-${(builtins.head found).version}";
  libraries = {
    "tauri-android" = "${vendored "tauri"}/mobile/android";
    "tauri-plugin-dialog" = "${vendored "tauri-plugin-dialog"}/android";
    "tauri-plugin-opener" = "${vendored "tauri-plugin-opener"}/android";
  };

  package = "org.commonty.app";
  # the Kotlin tauri and wry write for the app (their build scripts, with
  # what tauri's CLI sets), and their ProGuard rules: made here the same way,
  # and held to what the build scripts wrote (`rustLib`)
  kotlin = pkgs.runCommand "commonty-android-kotlin" { } ''
    mkdir -p $out/generated
    for f in ${vendored "tauri"}/mobile/android-codegen/* ${vendored "wry"}/src/android/kotlin/*; do
      name=$(basename $f)
      case $name in
        *.kt) printf '/* THIS FILE IS AUTO-GENERATED. DO NOT MODIFY!! */\n\n' ;;
        *.pro) printf '# THIS FILE IS AUTO-GENERATED. DO NOT MODIFY!!\n\n' ;;
      esac > $out/generated/$name
      sed -e 's/{{package}}/${package}/g' -e 's/{{package-unescaped}}/${package}/g' \
        -e 's/{{library}}/commonty_app/g' -e 's/{{class-extension}}//g' -e 's/{{class-init}}//g' \
        $f >> $out/generated/$name
    done
    # tauri's codegen file has its own header
    sed -i '1,2d' $out/generated/TauriActivity.kt
    sed 's/\$PACKAGE/${package}/g' ${vendored "tauri"}/mobile/proguard-tauri.pro > $out/proguard-tauri.pro
  '';

  # the emulator and one system, for tests/android: an Android 13 phone's (the
  # test phone's), and Android TV's, whose 64-bit image starts with Android 16
  emulatorSdk = emulated "33" "google_apis";
  tvSdk = emulated "36" "android-tv";
  emulated =
    platform: image:
    (apkgs.androidenv.composeAndroidPackages {
      platformVersions = [ platform ];
      includeEmulator = true;
      includeSystemImages = true;
      systemImageTypes = [ image ];
      abiVersions = [ "x86_64" ];
      includeNDK = false;
      includeCmake = false;
    }).androidsdk;

  targets = {
    arm64-v8a = "aarch64-linux-android";
    armeabi-v7a = "armv7-linux-androideabi";
    x86_64 = "x86_64-linux-android";
  };

  # what a build for a phone's processor asks of the NDK
  setup =
    abi:
    let
      target = targets.${abi};
      env = lib.toUpper (builtins.replaceStrings [ "-" ] [ "_" ] target);
      under = builtins.replaceStrings [ "-" ] [ "_" ] target;
      # the NDK's own name for the target's compiler
      clang = builtins.replaceStrings [ "armv7-" ] [ "armv7a-" ] target;
    in
    ''
      export HOME=$TMPDIR
      tc=${ndk}/toolchains/llvm/prebuilt/linux-x86_64/bin
      export CC_${under}=$tc/${clang}28-clang CXX_${under}=$tc/${clang}28-clang++ AR_${under}=$tc/llvm-ar
      export CARGO_TARGET_${env}_LINKER=$tc/${clang}28-clang
      # the NDK's toolchain takes its ABI as a CMake setting, never from the environment
      mkdir -p $TMPDIR/cmake
      printf 'set(ANDROID_ABI ${abi})\nset(ANDROID_PLATFORM android-28)\ninclude(${ndk}/build/cmake/android.toolchain.cmake)\n' > $TMPDIR/cmake/android.toolchain.cmake
      export CMAKE_TOOLCHAIN_FILE_${under}=$TMPDIR/cmake/android.toolchain.cmake
      # libopus asks for a CMake older than 3.5, which CMake 4 refuses without this
      export CMAKE_POLICY_VERSION_MINIMUM=3.5
      export ANDROID_NDK_HOME=${ndk} ANDROID_NDK_ROOT=${ndk}
    '';

  # the window's crate as the phone's library, for one processor; with
  # `lint`, clippy over the app's crates for it instead, as the other
  # systems' CI runs it (alone: two Rust builds at once outgrow the build
  # machines' build space)
  rustLib =
    abi:
    {
      lint ? false,
      # built only once this is: the emulator's system image unpacks into the
      # same build space, and the two at once outgrow it
      after ? null,
      # the translator's scripted words, for the emulator test's build alone
      standIn ? false,
    }:
    let
      target = targets.${abi};
    in
    pkgs.stdenv.mkDerivation {
      pname = "commonty-app-android-${abi}${lib.optionalString lint "-clippy"}";
      inherit version src cargoDeps;
      env = lib.optionalAttrs (after != null) { BUILT_AFTER = "${after}"; };
      nativeBuildInputs = [
        rust
        pkgs.rustPlatform.cargoSetupHook
        # Music's opus crate builds libopus with CMake, for the phone with the NDK's toolchain
        pkgs.cmake
      ];
      # cmake is for that build script only, not this derivation's own configure step
      dontUseCmakeConfigure = true;
      # minSdk in app/android/app/build.gradle.kts
      buildPhase = ''
        runHook preBuild
        ${setup abi}
        # thin, where the other systems' releases have the whole program in one
        # piece (Cargo.toml, profile.app): that one step outgrew 13 GB of
        # memory here. Thin takes about half, for a library a sixth larger
        export CARGO_PROFILE_APP_LTO=thin
        export WRY_ANDROID_PACKAGE=${package} TAURI_ANDROID_PACKAGE_UNESCAPED=${package} WRY_ANDROID_LIBRARY=commonty_app
        mkdir -p $TMPDIR/project/app $TMPDIR/kotlin
        export WRY_ANDROID_KOTLIN_FILES_OUT_DIR=$TMPDIR/kotlin TAURI_ANDROID_PROJECT_PATH=$TMPDIR/project
        ${
          if lint then
            "cargo clippy --offline --frozen --no-deps --target ${target} -p commonty-app -p commonty-app-keystore -p commonty-app-authn -p commonty-app-core --lib -- -D warnings"
          else
            "cargo rustc --offline --frozen --profile app --target ${target} -p commonty-app --lib --crate-type cdylib${lib.optionalString standIn " --features stand-in"}"
        }
        runHook postBuild
      '';
      doCheck = !lint;
      # the Kotlin and the Gradle projects made here are the ones the APK is built from
      checkPhase = ''
        diff -r ${kotlin}/generated $TMPDIR/kotlin
        diff ${kotlin}/proguard-tauri.pro $TMPDIR/project/app/proguard-tauri.pro
        grep -o "include ':[a-z-]*'" $TMPDIR/project/tauri.settings.gradle | sort > found
        printf "include ':%s'\n" ${lib.concatStringsSep " " (lib.attrNames libraries)} | sort > wanted
        diff wanted found
      '';
      installPhase =
        if lint then
          "touch $out"
        else
          ''
            mkdir -p $out/${abi}
            cp target/${target}/app/libcommonty_app.so $out/${abi}/
          '';
    };

  # The engine's small networks (core/ai/engine, net.rs) built for a phone, and their tests run on its processor by
  # qemu: the makers' files must give the numbers they give on a computer
  nets =
    let
      models = import ../core/ai/models.nix { inherit (pkgs) fetchurl; };
    in
    pkgs.stdenv.mkDerivation {
      pname = "commonty-ai-engine-android-test";
      inherit version cargoDeps;
      src = rustPkgs.cargoSource (import ./sources.nix ++ engine ++ [ ../core/ai/engine/tests ../core/ai/faces/tests ]);
      nativeBuildInputs = [
        rust
        pkgs.rustPlatform.cargoSetupHook
        pkgs.cmake
      ];
      dontUseCmakeConfigure = true;
      env = {
        COMMONTY_TEST_FACE_FINDER = models.faceFinder;
        COMMONTY_TEST_FACE_POINTS = models.facePoints;
        COMMONTY_TEST_SFACE = models.sface;
        COMMONTY_TEST_AURAFACE = models.auraface;
        COMMONTY_TEST_TEXT_FINDS = models.textFinds;
        COMMONTY_TEST_TEXT_READS = models.textReads;
        # a program with the phone's own libraries in it, as there is no phone here to load them from
        CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = "-C target-feature=+crt-static";
        CARGO_TARGET_AARCH64_LINUX_ANDROID_RUNNER = "${pkgs.qemu-user}/bin/qemu-aarch64";
      };
      buildPhase = ''
        ${setup "arm64-v8a"}
        cargo test --offline --frozen --target aarch64-linux-android -p commonty-ai-engine -p commonty-ai-faces --test net --test models
        cargo test --offline --frozen --target aarch64-linux-android -p commonty-looks --features testing --lib
      '';
      installPhase = "touch $out";
    };

  # the live translator's own libraries (core/translate): the GPU's half and
  # the listener's
  translate = import ../core/translate/native/package.nix { inherit pkgs lib ndk; };
  listen = import ../core/translate/native/listen.nix { inherit pkgs lib ndk; };

  gradle = apkgs.gradle;
  settings = pkgs.writeText "tauri.settings.gradle" (
    lib.concatStrings (
      lib.mapAttrsToList (name: _: ''
        include ':${name}'
        project(':${name}').projectDir = new File(rootDir, 'libs/${name}')
      '') libraries
    )
  );

  # The APK: `abis` the processors it carries, `buildType` release (unsigned)
  # or check
  apk =
    {
      abis,
      buildType ? "release",
      after ? null,
    }:
    pkgs.stdenv.mkDerivation (finalAttrs: {
      pname = "commonty-android-${buildType}";
      inherit version;
      src = lib.fileset.toSource {
        root = ./android;
        fileset = lib.fileset.difference ./android (lib.fileset.maybeMissing ./android/deps.json);
      };
      nativeBuildInputs = [
        gradle
        apkgs.jdk17
      ];
      mitmCache = mavenFiles {
        pkg = apk { abis = [ ]; };
        data = ./android/deps.json;
      };
      env = {
        ANDROID_HOME = sdkRoot;
        ANDROID_SDK_ROOT = sdkRoot;
        JAVA_HOME = apkgs.jdk17.home;
      };
      gradleFlags = [
        "-Dorg.gradle.java.home=${apkgs.jdk17.home}"
        # Maven's aapt2 is built for other Linuxes: the SDK's runs here
        "-Pandroid.aapt2FromMavenOverride=${sdkRoot}/build-tools/${buildTools}/aapt2"
        "-Pcommonty.versionName=${version}"
        "-Pcommonty.versionCode=${versionCode}"
      ];
      gradleBuildTask = "assemble${lib.toUpper (lib.substring 0 1 buildType)}${lib.substring 1 (-1) buildType}";
      # updating deps.json runs the whole build, which fetches what it uses
      gradleUpdateTask = finalAttrs.gradleBuildTask;
      preBuild = ''
        export HOME=$TMPDIR
        cp ${settings} tauri.settings.gradle
        mkdir -p libs
        ${lib.concatStrings (
          lib.mapAttrsToList (name: path: ''
            cp -r ${path} libs/${name}
          '') libraries
        )}
        chmod -R u+w libs
        mkdir -p app/src/main/java/org/commonty/app/generated app/src/main/jniLibs
        cp ${kotlin}/generated/*.kt app/src/main/java/org/commonty/app/generated/
        cp ${kotlin}/generated/proguard-wry.pro ${kotlin}/proguard-tauri.pro app/
        ${lib.concatMapStrings (abi: ''
          cp -r ${rustLib abi { inherit after; standIn = abi == "x86_64"; }}/${abi} app/src/main/jniLibs/
        '') abis}
        ${
          # the translator runs on a phone's GPU; an emulator has none, and says so
          lib.optionalString (lib.elem "arm64-v8a" abis) ''
            chmod -R u+w app/src/main/jniLibs
            cp ${translate}/arm64-v8a/*.so ${listen}/arm64-v8a/*.so app/src/main/jniLibs/arm64-v8a/
          ''
        }
        chmod -R u+w app
      '';
      installPhase = ''
        mkdir -p $out
        find app/build/outputs/apk -name '*.apk' -exec cp {} $out/commonty.apk \;
        test -f $out/commonty.apk
        # Tauri's default icon nowhere in it
        ${pkgs.python3}/bin/python3 -B ${./logo}/scan.py --built $out
      '';
      meta.sourceProvenance = with lib.sourceTypes; [
        fromSource
        binaryBytecode
      ];
    });
in
{
  inherit
    rust
    sdk
    emulatorSdk
    tvSdk
    ;
  inherit rustLib translate listen nets;
  # what phones install: arm64, unsigned
  release = apk { abis = [ "arm64-v8a" ]; };
  # what a TV whose Android is 32-bit installs, unsigned: many are, also on
  # 64-bit processors. A release's and the daily run's (android-tv.yml), no change's
  tv = apk { abis = [ "armeabi-v7a" ]; };
  # what the emulator runs
  check = apk {
    abis = [ "x86_64" ];
    buildType = "check";
    after = emulatorSdk;
  };
  # a UnifiedPush distributor for the emulator test only (tests/android/distributor)
  testDistributor = pkgs.stdenv.mkDerivation {
    pname = "commonty-test-distributor";
    version = "1";
    src = ../tests/android/distributor;
    nativeBuildInputs = [
      gradle
      apkgs.jdk17
    ];
    # the app's pinned Maven files hold all it uses
    inherit ((apk { abis = [ ]; })) mitmCache;
    env = {
      ANDROID_HOME = sdkRoot;
      ANDROID_SDK_ROOT = sdkRoot;
      JAVA_HOME = apkgs.jdk17.home;
    };
    gradleFlags = [
      "-Dorg.gradle.java.home=${apkgs.jdk17.home}"
      "-Pandroid.aapt2FromMavenOverride=${sdkRoot}/build-tools/${buildTools}/aapt2"
    ];
    gradleBuildTask = "assembleDebug";
    preBuild = "export HOME=$TMPDIR";
    installPhase = ''
      mkdir -p $out
      cp app/build/outputs/apk/debug/app-debug.apk $out/distributor.apk
    '';
  };
  # the same, for a real phone (the test phone; arm64)
  phone = apk {
    abis = [ "arm64-v8a" ];
    buildType = "check";
  };
  depsUpdate = (apk { abis = [ ]; }).mitmCache.updateScript;
}
