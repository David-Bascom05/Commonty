S=/tmp/claude-0/s/347666315134/scratchpad; . $S/env.sh; cd ${1:-$S/and}/app
ndk=$S/ndk/android-ndk-r29; tc=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$tc/aarch64-linux-android28-clang CXX_aarch64_linux_android=$tc/aarch64-linux-android28-clang++
export AR_aarch64_linux_android=$tc/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$tc/aarch64-linux-android28-clang
export ANDROID_NDK_HOME=$ndk ANDROID_NDK_ROOT=$ndk WRY_ANDROID_PACKAGE=org.commonty.app TAURI_ANDROID_PACKAGE_UNESCAPED=org.commonty.app WRY_ANDROID_LIBRARY=commonty_app
mkdir -p $S/ndk/t/project/app $S/ndk/t/kotlin; export WRY_ANDROID_KOTLIN_FILES_OUT_DIR=$S/ndk/t/kotlin TAURI_ANDROID_PROJECT_PATH=$S/ndk/t/project CARGO_TARGET_DIR=$S/ndk/target
p=$(sed -n '/cargo clippy --no-deps --target aarch64/,/-- \$DENY/p' ../.github/workflows/app.yml | grep -oE '\-p commonty-app[a-z-]*' | tr '\n' ' ')
echo "crates: $p"; a=$(date +%s)
cargo clippy --locked --no-deps --target aarch64-linux-android --lib --keep-going $p -- -D warnings; r=$?
echo "android clippy exit $r, $(( $(date +%s)-a )) s, $(git rev-parse --short HEAD), tree clean: $(git status --porcelain | wc -l)"
