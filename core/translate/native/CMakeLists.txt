# The native engines (the translator and the recogniser), over a llama.cpp source tree:
#   cmake -S core/translate/native -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
# For the phone add the NDK's toolchain (docs/design/translator.md, The phone session).
cmake_minimum_required(VERSION 3.18)
project(translate-native CXX C)
set(CMAKE_CXX_STANDARD 17)
set(LLAMA "" CACHE PATH "llama.cpp's source")
foreach(off BUILD_SHARED_LIBS LLAMA_BUILD_TESTS LLAMA_BUILD_EXAMPLES LLAMA_BUILD_TOOLS LLAMA_BUILD_SERVER LLAMA_BUILD_COMMON LLAMA_BUILD_APP LLAMA_BUILD_UI)
  set(${off} OFF CACHE BOOL "" FORCE)
endforeach()
set(LLAMA_BUILD_MTMD ON CACHE BOOL "" FORCE)
add_subdirectory(${LLAMA} llama)
add_executable(mt mt.cpp)
target_include_directories(mt PRIVATE ${LLAMA}/vendor)
target_link_libraries(mt PRIVATE llama)
add_executable(asr asr.cpp)
target_include_directories(asr PRIVATE ${LLAMA}/vendor ${LLAMA}/tools/mtmd)
target_link_libraries(asr PRIVATE llama mtmd)
