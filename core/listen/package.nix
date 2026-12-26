# libcommonty_listen.so: the streaming recogniser of the live translator and of Dictation (X-ASR, a transducer over ONNX Runtime),
# for a computer. One source, native/listen.cpp, the file core/translate has for the phone; its ONNX Runtime is our own build
# (native/onnxruntime), with the operators the networks use and no reports to anyone. The library gives three functions of ours and
# nothing else, needs only the system's C library, and reaches no network. The same file goes into the deb, the rpm and the AppImage, so it
# must load where there is no Nix: no search path of its own, and no newer C library than the packages' own (Ubuntu 24.04's, 2.39). The
# checks below fail when any of that stops being true.
{
  lib,
  pkgs,
}:
let
  onnxruntime = import ./native/onnxruntime/package.nix { inherit pkgs lib; };
  cc = pkgs.stdenv.cc;
in
pkgs.stdenv.mkDerivation {
  pname = "commonty-listen";
  version = "1";
  dontUnpack = true;
  nativeBuildInputs = [ pkgs.binutils pkgs.python3 pkgs.patchelf ];
  passthru = { inherit onnxruntime; };
  buildPhase = ''
    runHook preBuild
    g++ -std=c++17 -O2 -Wall -Wextra -Werror -shared -fPIC -fvisibility=hidden -static-libstdc++ -static-libgcc \
      -isystem ${onnxruntime}/include ${./native/listen.cpp} -Wl,--start-group ${onnxruntime}/lib/*.a -Wl,--end-group \
      -Wl,--exclude-libs,ALL -Wl,--version-script=${./native/exports.map} -Wl,-z,noexecstack -Wl,--gc-sections -Wl,-s -lpthread -ldl -lm -o libcommonty_listen.so
    patchelf --remove-rpath libcommonty_listen.so
    runHook postBuild
  '';
  doCheck = true;
  checkPhase = ''
    bash ${./native/offline.sh} libcommonty_listen.so 'commonty_listen_close commonty_listen_hear commonty_listen_open' 'libc.so.6 libdl.so.2 libm.so.6 libpthread.so.0 ld-linux-x86-64.so.2' 2.39
    # it opens, refuses what is not a model and says why, and takes no sound it was not given
    python3 ${./native/abi_test.py} ./libcommonty_listen.so
  '';
  installPhase = ''
    install -D -m755 libcommonty_listen.so $out/lib/libcommonty_listen.so
    install -D -m644 ${onnxruntime}/LICENSE $out/share/licenses/commonty-listen/onnxruntime-LICENSE
    install -D -m644 ${onnxruntime}/ThirdPartyNotices.txt $out/share/licenses/commonty-listen/onnxruntime-ThirdPartyNotices.txt
  '';
}
