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
set(WHISPER_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_SERVER OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TOOLS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_SERVER OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_COMMON OFF CACHE BOOL "" FORCE)
set(LLAMA_CURL OFF CACHE BOOL "" FORCE)
# The graphics card's backend, when the build has what it needs (Vulkan's headers and its shader compiler): ggml then finds
# the cards at run time through the system's Vulkan loader, which it opens itself, so that a computer with no loader still
# starts and uses the processor. COMMONTY_VULKAN=OFF builds the processor alone.
if (NOT DEFINED COMMONTY_VULKAN)
  set(COMMONTY_VULKAN ON)
endif()
if (COMMONTY_VULKAN AND NOT APPLE)
  find_package(Vulkan QUIET COMPONENTS glslc)
  if (Vulkan_FOUND AND Vulkan_GLSLC_EXECUTABLE)
    set(GGML_VULKAN ON CACHE BOOL "" FORCE)
    message(STATUS "commonty: the Vulkan backend is built (glslc ${Vulkan_GLSLC_EXECUTABLE})")
  else()
    message(STATUS "commonty: no Vulkan headers or glslc here: the processor only")
  endif()
endif()
set(V ${CMAKE_CURRENT_SOURCE_DIR}/../vendor)
# one ggml for both: whisper.cpp and llama.cpp skip their own when the target exists
# (the ggml is llama.cpp's own, which is the newer; llama goes first so the target exists)
add_subdirectory(${V}/llama.cpp llama EXCLUDE_FROM_ALL)
add_subdirectory(${V}/whisper.cpp whisper EXCLUDE_FROM_ALL)
# mtmd: llama.cpp's way of giving a model sound (the audio encoder and its glue): what Qwen3-ASR is run through. Its own
# CMake file is for the whole of llama.cpp's tools; this is the same list of sources, without the command line and the tests.
file(GLOB MTMD_MODELS ${V}/llama.cpp/tools/mtmd/models/*.cpp)
add_library(mtmd STATIC
    ${V}/llama.cpp/tools/mtmd/mtmd.cpp
    ${V}/llama.cpp/tools/mtmd/mtmd-audio.cpp
    ${V}/llama.cpp/tools/mtmd/mtmd-image.cpp
    ${V}/llama.cpp/tools/mtmd/mtmd-helper.cpp
    ${V}/llama.cpp/tools/mtmd/clip.cpp
    ${MTMD_MODELS})
target_link_libraries(mtmd PUBLIC ggml llama)
target_include_directories(mtmd PUBLIC ${V}/llama.cpp/tools/mtmd)
target_include_directories(mtmd PRIVATE ${V}/llama.cpp ${V}/llama.cpp/vendor ${V}/llama.cpp/ggml/include)
target_compile_features(mtmd PRIVATE cxx_std_17)
find_package(Threads REQUIRED)
target_link_libraries(mtmd PRIVATE Threads::Threads)
add_library(commonty_engine STATIC shim.cpp shim_dev.cpp shim_llama.cpp shim_asr.cpp)
if (GGML_VULKAN)
  # three Vulkan functions given here, so that the system's loader is opened at run time and not linked (vk_shim.cpp). Its own
  # library, linked after ggml-vulkan (build.rs), or the linker would not take it for the symbols that library asks for
  add_library(commonty_vk STATIC vk_shim.cpp)
  target_include_directories(commonty_vk PRIVATE ${Vulkan_INCLUDE_DIR})
  add_dependencies(commonty_engine commonty_vk)
endif()
target_include_directories(commonty_engine PRIVATE ${V}/whisper.cpp/include ${V}/llama.cpp/include ${V}/llama.cpp/ggml/include ${V}/llama.cpp/tools/mtmd)
target_link_libraries(commonty_engine PUBLIC mtmd whisper llama)
