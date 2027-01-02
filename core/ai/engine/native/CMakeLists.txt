cmake_minimum_required(VERSION 3.14)
project(commonty_engine C CXX)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_NATIVE OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)
# The instruction sets of an ordinary computer, named here and not left to ggml's defaults, which turn them all off in a
# reproducible build (the Nix build) and on in any other: the speech model is about three times slower without them. They
# are the sets of about every x86-64 computer since 2013 (Haswell); the engine says so, and does not start, on one without
# (`commonty_ai_engine::cpu_supported`). Nothing is built for the machine that builds it (GGML_NATIVE stays off).
if (CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64|amd64")
  set(GGML_SSE42 ON CACHE BOOL "" FORCE)
  set(GGML_AVX ON CACHE BOOL "" FORCE)
  set(GGML_AVX2 ON CACHE BOOL "" FORCE)
  set(GGML_BMI2 ON CACHE BOOL "" FORCE)
  set(GGML_FMA ON CACHE BOOL "" FORCE)
  set(GGML_F16C ON CACHE BOOL "" FORCE)
endif()
# A Mac computes on its processor, with Apple's own Accelerate
set(GGML_METAL OFF CACHE BOOL "" FORCE)
set(GGML_BLAS OFF CACHE BOOL "" FORCE)
if (MSVC)
  # the sources are UTF-8, and M_PI is asked for by name
  add_compile_options(/utf-8 /bigobj)
  add_compile_definitions(_USE_MATH_DEFINES _CRT_SECURE_NO_WARNINGS)
endif()
set(GGML_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(GGML_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TOOLS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_SERVER OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_COMMON OFF CACHE BOOL "" FORCE)
set(LLAMA_CURL OFF CACHE BOOL "" FORCE)
# the GPU through Vulkan (the `vulkan` feature): glslc and the headers at build time only, the
# system's loader opened at run time by vk_loader.cpp
option(COMMONTY_VULKAN "the GPU through Vulkan" OFF)
set(GGML_VULKAN ${COMMONTY_VULKAN} CACHE BOOL "" FORCE)
set(V ${CMAKE_CURRENT_SOURCE_DIR}/../vendor)
# A phone: the networks that look at a picture (src/net.rs, src/looks.rs) and the ggml they need, nothing of speech or language. Each
# function in a part of its own, so that the app's linker leaves out what nobody calls
option(COMMONTY_NETS_ONLY "the small networks alone" OFF)
if (COMMONTY_NETS_ONLY)
  add_compile_options(-ffunction-sections -fdata-sections)
  add_subdirectory(${V}/llama.cpp/ggml ggml EXCLUDE_FROM_ALL)
  add_library(commonty_engine STATIC shim_net.cpp shim_looks.cpp shim_log.cpp)
  target_compile_definitions(commonty_engine PRIVATE COMMONTY_NETS_ONLY)
  target_link_libraries(commonty_engine PUBLIC ggml)
  if (CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64")
    set_source_files_properties(shim_net.cpp PROPERTIES COMPILE_OPTIONS "-mavx2;-mfma")
  endif()
  target_compile_features(commonty_engine PRIVATE cxx_std_17)
  set_target_properties(commonty_engine PROPERTIES CXX_EXTENSIONS OFF)
  return()
endif()
# one ggml for both: llama.cpp's own, which is the newer
add_subdirectory(${V}/llama.cpp llama EXCLUDE_FROM_ALL)
find_package(Threads REQUIRED)
# whisper.cpp: its one source and what it always includes. Its own CMake file also builds the parakeet model, unused here.
add_library(whisper STATIC ${V}/whisper.cpp/src/whisper.cpp ${V}/whisper.cpp/src/aneforge/whisper-aneforge.cpp)
target_include_directories(whisper PUBLIC ${V}/whisper.cpp/src ${V}/whisper.cpp/include)
target_compile_features(whisper PUBLIC cxx_std_11)
target_compile_definitions(whisper PRIVATE WHISPER_VERSION="1.9.6")
target_link_libraries(whisper PUBLIC ggml Threads::Threads)
# mtmd: llama.cpp's way of giving a model sound (the audio encoder and its glue): what Qwen3-ASR is run through. Its own
# CMake file is for the whole of llama.cpp's tools; this is the same list of sources, without the command line and the tests.
file(GLOB MTMD_MODELS ${V}/llama.cpp/tools/mtmd/models/*.cpp)
add_library(mtmd STATIC
    ${V}/llama.cpp/tools/mtmd/mtmd.cpp
    ${V}/llama.cpp/tools/mtmd/mtmd-audio.cpp
    ${V}/llama.cpp/tools/mtmd/mtmd-image.cpp
    ${V}/llama.cpp/tools/mtmd/clip.cpp
    ${MTMD_MODELS})
target_link_libraries(mtmd PUBLIC ggml llama)
target_include_directories(mtmd PUBLIC ${V}/llama.cpp/tools/mtmd)
target_include_directories(mtmd PRIVATE ${V}/llama.cpp ${V}/llama.cpp/ggml/include)
target_compile_features(mtmd PRIVATE cxx_std_17)
target_link_libraries(mtmd PRIVATE Threads::Threads)
add_library(commonty_engine STATIC shim.cpp shim_eight.cpp shim_log.cpp shim_dev.cpp shim_llama.cpp shim_asr.cpp shim_net.cpp shim_sam.cpp shim_owl.cpp shim_looks.cpp)
target_include_directories(commonty_engine PRIVATE ${V}/whisper.cpp/include ${V}/llama.cpp/include ${V}/llama.cpp/ggml/include ${V}/llama.cpp/tools/mtmd)
target_link_libraries(commonty_engine PUBLIC mtmd whisper llama)
# the sums of a picture's network (shim_net.cpp) with the same instruction sets as ggml's above
if (CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64|amd64")
  set_source_files_properties(shim_net.cpp PROPERTIES COMPILE_OPTIONS "$<IF:$<CXX_COMPILER_ID:MSVC>,/arch:AVX2,-mavx2;-mfma>")
endif()
# asked for by name: Microsoft's compiler takes an older C++ unless told, gcc and clang do not; and nothing of gcc's own C++
target_compile_features(commonty_engine PRIVATE cxx_std_17)
set_target_properties(commonty_engine PROPERTIES CXX_EXTENSIONS OFF)
if (COMMONTY_VULKAN)
  add_library(commonty_vkloader STATIC vk_loader.cpp)
  target_compile_features(commonty_vkloader PRIVATE cxx_std_17)
  add_dependencies(commonty_engine commonty_vkloader)
endif()
