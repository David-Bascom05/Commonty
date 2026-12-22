# The batch kernels' correctness tests (docs/design/translator.md, Batch
# kernels): the GPU's, and when building for Arm the CPU's, over a llama.cpp source tree with this folder's patches applied:
#   cmake -S core/translate/native/ggml -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake_minimum_required(VERSION 3.18)
project(translate-kernels CXX C)
set(CMAKE_CXX_STANDARD 17)
set(LLAMA "" CACHE PATH "llama.cpp's source, patched")
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
option(KERNELS_GPU "build the Vulkan kernels' test" ON)
if(KERNELS_GPU)
    set(GGML_VULKAN ON CACHE BOOL "" FORCE)
endif()
add_subdirectory(${LLAMA}/ggml ggml)
if(KERNELS_GPU)
    add_executable(test-kernels test-kernels.cpp)
    target_link_libraries(test-kernels PRIVATE ggml ggml-cpu ggml-vulkan)
endif()
if(CMAKE_SYSTEM_PROCESSOR MATCHES "aarch64|arm64")
    # the CPU's batch kernels, which need i8mm
    add_executable(test-cpu-kernels test-cpu-kernels.cpp)
    target_include_directories(test-cpu-kernels PRIVATE ${LLAMA}/ggml/src ${LLAMA}/ggml/src/ggml-cpu)
    target_link_libraries(test-cpu-kernels PRIVATE ggml ggml-cpu)
    target_link_options(test-cpu-kernels PRIVATE
        -Wl,--wrap=ggml_commonty_q6_K_q8_K -Wl,--wrap=ggml_commonty_gemm_q4_K_8x8_q8_K
        -Wl,--wrap=ggml_commonty_gemm_q6_K_8x8_q8_K)
endif()
