# libcommonty_listen.so for a phone (app/android.nix puts it in the APK): the
# listener over our own build of ONNX Runtime
{
  pkgs,
  lib,
  ndk,
  abi ? "arm64-v8a",
  # minSdk in app/android/app/build.gradle.kts
  api ? "28",
}:
let
  onnxruntime = import ./onnxruntime/package.nix {
    inherit
      pkgs
      lib
      ndk
      abi
      api
      ;
  };
  tc = "${ndk}/toolchains/llvm/prebuilt/linux-x86_64/bin";
  target =
    {
      arm64-v8a = "aarch64-linux-android";
    }
    .${abi};
in
pkgs.runCommand "commonty-listen-${abi}" { passthru = { inherit onnxruntime; }; } ''
  ${tc}/${target}${api}-clang++ -std=c++17 -O2 -Wall -Wextra -Werror -shared -fPIC -fvisibility=hidden -static-libstdc++ \
    -isystem ${onnxruntime}/include ${./listen.cpp} -Wl,--start-group ${onnxruntime}/lib/*.a -Wl,--end-group \
    -Wl,--exclude-libs,ALL -Wl,--gc-sections -Wl,-z,start-stop-visibility=hidden -Wl,-z,max-page-size=16384 -Wl,-s -llog -o libcommonty_listen.so
  # the check itself still sees: one connection and it refuses
  echo 'int socket(int, int, int); int reaches(void) { return socket(2, 1, 0); }' > reaches.c
  ${tc}/${target}${api}-clang -shared -fPIC reaches.c -o reaches.so
  ! bash ${./offline.sh} ${tc} reaches.so reaches 'libc.so libdl.so' 2> why
  grep -q 'can reach further' why
  bash ${./offline.sh} ${tc} libcommonty_listen.so 'commonty_listen_close commonty_listen_hear commonty_listen_open' 'libc.so libdl.so liblog.so libm.so'
  install -D -m755 libcommonty_listen.so $out/${abi}/libcommonty_listen.so
''
