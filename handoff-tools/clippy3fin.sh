# clippy3.sh: CI's clippy steps for the crates this branch changes, one after another (app.yml); android's list is CI's whole one
S=/tmp/claude-0/s/831631675943/scratchpad; cd /tmp/claude-0/s/831631675943/scratchpad/finwt/app; export CARGO_BUILD_JOBS=${J:-2}; H=$(git rev-parse --short=12 HEAD); O=$S/clippy-fin.txt; echo "head $H" > $O
if [[ $1 == *android* ]]; then (
 ndk=$S/ndk/android-ndk-r27d; tc=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
 export CC_aarch64_linux_android=$tc/aarch64-linux-android28-clang CXX_aarch64_linux_android=$tc/aarch64-linux-android28-clang++ AR_aarch64_linux_android=$tc/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$tc/aarch64-linux-android28-clang ANDROID_NDK_HOME=$ndk ANDROID_NDK_ROOT=$ndk
 export WRY_ANDROID_PACKAGE=org.commonty.app TAURI_ANDROID_PACKAGE_UNESCAPED=org.commonty.app WRY_ANDROID_LIBRARY=commonty_app
 mkdir -p $S/andr/project/app $S/andr/kotlin; export WRY_ANDROID_KOTLIN_FILES_OUT_DIR=$S/andr/kotlin TAURI_ANDROID_PROJECT_PATH=$S/andr/project CARGO_TARGET_DIR=$S/target-android
 cargo clippy --no-deps --target aarch64-linux-android --lib --keep-going -p commonty-app -p commonty-app-keystore -p commonty-app-core -p commonty-app-authn -p commonty-app-device -p commonty-app-org -p commonty-app-photos -p commonty-app-movies -p commonty-app-pages -p commonty-app-mail -p commonty-app-git -p commonty-app-computers -p commonty-app-passwords -p commonty-app-files -p commonty-app-games -p commonty-app-updater -- -D warnings > $S/clippy-android.log 2>&1; echo "android exit $?" >> $O ); fi
if [[ $1 == *windows* ]]; then (export CARGO_TARGET_DIR=$S/target-win; cargo clippy --keep-going --target x86_64-pc-windows-gnu -p commonty-app --all-targets -- -D warnings > $S/clippy-windows.log 2>&1; echo "windows-gnu exit $?" >> $O); fi
if [[ $1 == *linux* ]]; then (export CARGO_TARGET_DIR=$S/target-lint; cargo clippy --keep-going -p commonty-app --all-targets -- -D warnings > $S/clippy-linux.log 2>&1; echo "linux exit $?" >> $O); fi
echo done >> $O
