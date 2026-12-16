#!/bin/bash
# Builds libakari_native_cuda.so and libakari_native_cpu.so inside an Ubuntu 26.04
# container, using the CUDA packages from Ubuntu's own archive (multiverse).
# The repository is mounted at /src; results go to /src/out/native.
#
#   docker run --rm -v "$PWD":/src -w /src ubuntu:26.04 bash os/build-native.sh
set -euo pipefail

OUT=/src/out/native
LLAMA_TAG=$(tr -d '[:space:]' < /src/native/LLAMA_VERSION)
export DEBIAN_FRONTEND=noninteractive

cp /src/os/rootfs/etc/apt/sources.list.d/ubuntu.sources /etc/apt/sources.list.d/ubuntu.sources
apt-get update
apt-get install -y --no-install-recommends build-essential cmake git ca-certificates file

# newest CUDA toolkit Ubuntu ships for this release (e.g. 13-1)
CUDA=$(apt-cache pkgnames cuda-nvcc- | grep -E '^cuda-nvcc-[0-9]+-[0-9]+$' | sed 's/^cuda-nvcc-//' | sort -V | tail -1 || true)
if [ -n "$CUDA" ]; then
    echo "== CUDA $CUDA from the Ubuntu archive"
    apt-get install -y --no-install-recommends \
        "cuda-nvcc-$CUDA" "cuda-cudart-dev-$CUDA" "cuda-cccl-$CUDA" "libcublas-dev-$CUDA" "cuda-nvml-dev-$CUDA" \
        || apt-get install -y --no-install-recommends "cuda-toolkit-$CUDA"
    NVCC=$(ls -d /usr/local/cuda-*/bin/nvcc 2>/dev/null | sort -V | tail -1)
else
    echo "== falling back to nvidia-cuda-toolkit"
    apt-get install -y --no-install-recommends nvidia-cuda-toolkit
    NVCC=/usr/bin/nvcc
fi
[ -x "$NVCC" ] || { echo "nvcc not found"; exit 1; }
"$NVCC" --version

rm -rf /tmp/llama.cpp
git clone --depth 1 --branch "$LLAMA_TAG" https://github.com/ggml-org/llama.cpp /tmp/llama.cpp

# portable x86-64 build (CPUs with AVX2)
COMMON=(-DLLAMA_DIR=/tmp/llama.cpp -DCMAKE_BUILD_TYPE=Release -DGGML_NATIVE=OFF
        -DGGML_AVX=ON -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON -DGGML_BMI2=ON)
JOBS=$(nproc)

cmake -S /src/native -B /tmp/b-cpu "${COMMON[@]}"
cmake --build /tmp/b-cpu -j"$JOBS" --target akari_native

CUDA_ARGS=(-DAKARI_CUDA=ON -DCMAKE_CUDA_COMPILER="$NVCC" -DCMAKE_CUDA_ARCHITECTURES=89-real)
if ! cmake -S /src/native -B /tmp/b-cuda "${COMMON[@]}" "${CUDA_ARGS[@]}"; then
    # nvcc may not accept the newest GCC yet: use an older host compiler
    echo "== retrying with g++-14 as the CUDA host compiler"
    apt-get install -y --no-install-recommends g++-14
    rm -rf /tmp/b-cuda
    cmake -S /src/native -B /tmp/b-cuda "${COMMON[@]}" "${CUDA_ARGS[@]}" -DCMAKE_CUDA_HOST_COMPILER=g++-14
fi
cmake --build /tmp/b-cuda -j"$JOBS" --target akari_native

mkdir -p "$OUT"
cp /tmp/b-cpu/libakari_native_cpu.so /tmp/b-cuda/libakari_native_cuda.so "$OUT/"
strip --strip-unneeded "$OUT"/*.so

# Which Ubuntu packages provide the CUDA runtime libraries this build links to.
# They are installed on the PC at first boot (nothing from NVIDIA is shipped in the image).
: > "$OUT/cuda-runtime-packages"
for lib in $(ldd "$OUT/libakari_native_cuda.so" | awk '/=> \// {print $3}' | grep -E 'libcu(da|blas)' || true); do
    real=$(readlink -f "$lib")
    pkg=$(dpkg -S "$real" 2>/dev/null | head -1 | cut -d: -f1 || true)
    [ -n "$pkg" ] && echo "$pkg" >> "$OUT/cuda-runtime-packages"
done
sort -u -o "$OUT/cuda-runtime-packages" "$OUT/cuda-runtime-packages"
echo "$LLAMA_TAG" > "$OUT/llama-version"
echo "${CUDA:-system}" > "$OUT/cuda-version"

echo "== CUDA runtime packages:"
cat "$OUT/cuda-runtime-packages"
echo "== libraries needed by the CUDA build:"
ldd "$OUT/libakari_native_cuda.so" | grep -E 'cu|nv' || true
ls -la "$OUT"
[ -s "$OUT/cuda-runtime-packages" ] || { echo "could not determine CUDA runtime packages"; exit 1; }
