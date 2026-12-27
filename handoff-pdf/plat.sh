# plat.sh <worktree> <android|windows> <name>: the lint of the CI's platform jobs, at the worktree's commit
S=/tmp/claude-0/s/717318220318/scratchpad; . $S/nolive.sh; cd $S/$1; export CARGO_INCREMENTAL=0 CARGO_TERM_COLOR=never CARGO_TARGET_DIR=$S/win/$2; rm -f $S/logs/$3.end
if [ $2 = android ]; then
ndk=$S/ndk/android-ndk-r28c; tc=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$tc/aarch64-linux-android28-clang CXX_aarch64_linux_android=$tc/aarch64-linux-android28-clang++ AR_aarch64_linux_android=$tc/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$tc/aarch64-linux-android28-clang ANDROID_NDK_HOME=$ndk ANDROID_NDK_ROOT=$ndk
export WRY_ANDROID_PACKAGE=org.commonty.app TAURI_ANDROID_PACKAGE_UNESCAPED=org.commonty.app WRY_ANDROID_LIBRARY=commonty_app; mkdir -p $S/ndk/project/app $S/ndk/kotlin; export WRY_ANDROID_KOTLIN_FILES_OUT_DIR=$S/ndk/kotlin TAURI_ANDROID_PROJECT_PATH=$S/ndk/project
cargo +1.101.0 clippy --locked --no-deps --target aarch64-linux-android --lib --keep-going -p commonty-app -p commonty-app-keystore -p commonty-app-core -p commonty-app-authn -p commonty-app-device -p commonty-app-org -p commonty-app-photos -p commonty-app-movies -p commonty-app-pages -p commonty-app-mail -p commonty-app-git -p commonty-app-computers -p commonty-app-passwords -p commonty-app-files -p commonty-shapes -p commonty-app-games -p commonty-app-updater -p commonty-shared-pdf -p commonty-pdf -p commonty-pdf-edit -- -D warnings > $S/logs/$3 2>&1
else
cargo +1.101.0 clippy --locked --target x86_64-pc-windows-gnu --keep-going -p commonty-app -p commonty-shared-pdf -p commonty-pdf -p commonty-pdf-edit --all-targets -- -D warnings > $S/logs/$3 2>&1
fi
echo "rc=$? $(git rev-parse HEAD)" > $S/logs/$3.end
