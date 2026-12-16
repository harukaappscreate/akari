# Akari native layer
# Copyright (c) 2026 haruka_apps — MIT License
#
# Builds libakari_native_<backend>.so with llama.cpp linked in statically.
#   cmake -S native -B build/native-cpu  -DLLAMA_DIR=/path/to/llama.cpp
#   cmake -S native -B build/native-cuda -DLLAMA_DIR=/path/to/llama.cpp -DAKARI_CUDA=ON
cmake_minimum_required(VERSION 3.22)
project(akari_native C CXX)

option(AKARI_CUDA "Build the CUDA variant" OFF)
set(LLAMA_DIR "" CACHE PATH "Path to a llama.cpp source tree")

if (NOT LLAMA_DIR OR NOT EXISTS "${LLAMA_DIR}/include/llama.h")
    message(FATAL_ERROR "Set -DLLAMA_DIR to a llama.cpp checkout (v1.1.1)")
endif()

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
if (NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE Release)
endif()

# llama.cpp as static libraries inside our shared library
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_COMMON OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TOOLS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_SERVER OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_APP OFF CACHE BOOL "" FORCE)
set(LLAMA_OPENSSL OFF CACHE BOOL "" FORCE)

if (AKARI_CUDA)
    set(GGML_CUDA ON CACHE BOOL "" FORCE)
    set(GGML_CUDA_GRAPHS ON CACHE BOOL "" FORCE)
    if (NOT CMAKE_CUDA_ARCHITECTURES)
        set(CMAKE_CUDA_ARCHITECTURES 89) # Ada Lovelace (RTX 40 series)
    endif()
    set(AKARI_BACKEND cuda)
else()
    set(AKARI_BACKEND cpu)
endif()

add_subdirectory(${LLAMA_DIR} llama.cpp EXCLUDE_FROM_ALL)

add_library(akari_native SHARED src/akn_llm.c src/akn_gpu.c)
target_include_directories(akari_native PUBLIC include)
target_compile_definitions(akari_native PRIVATE AKN_BACKEND="${AKARI_BACKEND}")
target_compile_options(akari_native PRIVATE -Wall -Wextra)
target_link_libraries(akari_native PRIVATE llama ggml ${CMAKE_DL_LIBS} pthread)
set_target_properties(akari_native PROPERTIES
    OUTPUT_NAME akari_native_${AKARI_BACKEND}
    LINKER_LANGUAGE CXX)
# export only the akn_* API
target_link_options(akari_native PRIVATE
    "-Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/akari_native.map"
    "-Wl,--exclude-libs,ALL")

add_executable(akn_selftest tests/selftest.c)
target_link_libraries(akn_selftest PRIVATE akari_native)
target_include_directories(akn_selftest PRIVATE include)

install(TARGETS akari_native LIBRARY DESTINATION lib/akari)
