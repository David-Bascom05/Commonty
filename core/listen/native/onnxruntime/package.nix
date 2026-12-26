# ONNX Runtime (MIT), which runs the listener's networks (../../package.nix), as
# static libraries for a computer. The recipe of core/translate/native/onnxruntime (the same version, source and
# dependencies, by hash, and the same operators.config), for this computer's own compiler instead of the phone's. From source,
# for two reasons: the released files report their use to Microsoft (Privacy.md in them), and carry every operator there is; ours
# has only those in operators.config. (This computer's compiler is newer than the phone's, and warns of things in ONNX Runtime's code
# that its own build turns into errors: not here.)
{
  pkgs,
  lib,
}:
let
  version = "1.32.0";
  # what its cmake/deps.txt names, of that what this build uses
  deps = {
    "github.com/abseil/abseil-cpp/archive/refs/tags/20250814.0.zip" =
      "sha256-sr3PZoLYy1PfNlvMXWwxiiLlWCHZl4oQ/bYUBMAm2v8=";
    "github.com/HowardHinnant/date/archive/refs/tags/v3.0.1.zip" =
      "sha256-9DALlvejBNTvm/bg+j3tchWffy0PYFvd4+AwoNunz58=";
    "github.com/eigen-mirror/eigen/archive/bc3b39870ecb690a623a3f49149a358b95c5781d/eigen-bc3b39870ecb690a623a3f49149a358b95c5781d.zip" =
      "sha256-hRVJ1cKJcbou0yLnZPPAWSkjXTcYfKolLwAZ6XVca4k=";
    "github.com/google/flatbuffers/archive/refs/tags/v23.5.26.zip" =
      "sha256-V71YDAdy/RpybDSri/BTJSk7xfnBZQYKiYr6H+7rleE=";
    "github.com/nlohmann/json/archive/refs/tags/v3.11.3.zip" =
      "sha256-BAIrBdgG61/3MCPCgLaGl9Erk+G3JnoLIqGjnsdXgGk=";
    "github.com/microsoft/GSL/archive/refs/tags/v4.2.1.zip" =
      "sha256-ySkdlfX25cVhmQ0GpYmwHYnlU9DzZvDOcj3ReI56YHY=";
    "github.com/boostorg/mp11/archive/refs/tags/boost-1.82.0.zip" =
      "sha256-gUMb3ETEOaMk4CwH7QZ/j1VkGf2G8ti0hv9WjfaqyJk=";
    "github.com/onnx/onnx/archive/refs/tags/v1.23.2.zip" =
      "sha256-jh1h5hMUwV/LWgsu5RLnETQopHtOfw5SXiLpMAmB+Tg=";
    "github.com/protocolbuffers/protobuf/releases/download/v33.6/protobuf-33.6.tar.gz" =
      "sha256-FkmNfceWfpsQBjITi6vUuGthWSvuzN1Vb2dTnZwjE1U=";
    "github.com/protocolbuffers/protobuf/releases/download/v33.6/protoc-33.6-linux-x86_64.zip" =
      "sha256-nEmWI5H/i1dUNCUJ78OIXbkd/hGjWOHpjJpxUY8K0Zk=";
    "github.com/pytorch/cpuinfo/archive/66ee79c038d70dad9f08705b2c9b3e58f6d8f512.zip" =
      "sha256-uTBEJj7gcum+NXe9pS9I1aTdn8uACRUpRxyNK/5ZIZ0=";
    "github.com/google/re2/archive/refs/tags/2024-07-02.zip" =
      "sha256-qDX+Vfvc2OgPOFhKsi0IQGYsZ/L+s2vWeUAtqWQdxx4=";
    "github.com/dcleblanc/SafeInt/archive/refs/tags/3.0.28.zip" =
      "sha256-P/vZov3/Rdp32j5yaemqUS6kO+1cOM6P2PPRBooDLD8=";
  };
in
pkgs.stdenv.mkDerivation {
  pname = "onnxruntime-reduced";
  inherit version;
  src = pkgs.fetchurl {
    # the commit of v${version}
    url = "https://github.com/microsoft/onnxruntime/archive/fab30a46491a40f5e4c968b80e8a59acbbb91b53.tar.gz";
    hash = "sha256-teVo6ZDdB/n4pIJ3uu3tAH2zOBVtDyxvwedd5DQLCmg=";
  };
  # its build looks here before it asks the network
  postPatch = lib.concatLines (
    lib.mapAttrsToList (path: hash: ''
      install -D -m644 ${
        pkgs.fetchurl {
          url = "https://${path}";
          inherit hash;
        }
      } mirror/${path}
    '') deps
  );
  nativeBuildInputs = [
    pkgs.cmake
    pkgs.ninja
    # its tool for operators.config imports it
    (pkgs.python3.withPackages (p: [ p.flatbuffers ]))
    pkgs.unzip
  ];
  dontUseCmakeConfigure = true;
  dontStrip = true;
  dontPatchELF = true;
  buildPhase = ''
    runHook preBuild
    out_=$NIX_BUILD_TOP/out
    python3 tools/ci_build/reduce_op_kernels.py --cmake_build_dir $out_ ${./operators.config}
    # its own protoc runs while it builds
    mkdir -p $NIX_BUILD_TOP/protoc && unzip -q mirror/github.com/protocolbuffers/protobuf/releases/download/*/protoc-*-linux-x86_64.zip -d $NIX_BUILD_TOP/protoc
    chmod +x $NIX_BUILD_TOP/protoc/bin/protoc
    patchelf --set-interpreter ${pkgs.stdenv.cc.bintools.dynamicLinker} $NIX_BUILD_TOP/protoc/bin/protoc || true
    cmake -S cmake -B $out_ -G Ninja -DCMAKE_BUILD_TYPE=Release \
      -Donnxruntime_DEV_MODE=OFF "-DCMAKE_CXX_FLAGS=-Wno-error -Wno-maybe-uninitialized -Wno-array-bounds -Wno-stringop-overflow -Wno-dangling-reference" -DCMAKE_C_FLAGS=-Wno-error -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DFETCHCONTENT_TRY_FIND_PACKAGE_MODE=NEVER -DONNX_CUSTOM_PROTOC_EXECUTABLE=$NIX_BUILD_TOP/protoc/bin/protoc \
      -Donnxruntime_USE_TELEMETRY=OFF -Donnxruntime_REDUCED_OPS_BUILD=ON \
      -Donnxruntime_BUILD_UNIT_TESTS=OFF -Donnxruntime_BUILD_SHARED_LIB=OFF -Donnxruntime_DISABLE_ML_OPS=ON \
      -Donnxruntime_DISABLE_GENERATION_OPS=ON -Donnxruntime_DISABLE_DEVICE_DISCOVERY=ON -Donnxruntime_DISABLE_EXTERNAL_INITIALIZERS=ON
    ninja -C $out_ -j $NIX_BUILD_CORES
    runHook postBuild
  '';
  installPhase = ''
    mkdir -p $out/lib $out/include
    find $NIX_BUILD_TOP/out -name '*.a' -exec cp {} $out/lib/ \;
    cp include/onnxruntime/core/session/*.{h,inc} $out/include/
    cp LICENSE ThirdPartyNotices.txt $out/
  '';
}
