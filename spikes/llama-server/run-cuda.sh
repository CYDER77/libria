#!/usr/bin/env bash
# Runs the spike on an NVIDIA machine with llama.cpp's official Linux CUDA
# build. Not run by the spike's author: the machine it was written on has no
# NVIDIA GPU. Usage, from spikes/llama-server:
#   ./run-cuda.sh <work folder> <model.gguf> [reasoning-model.gguf]
set -euo pipefail

BUILD=b13368
WORK=${1:?work folder}
MODEL=${2:?model}
REASONING=${3:-}
BASE=https://github.com/ggml-org/llama.cpp/releases/download/$BUILD
ENGINE=llama-$BUILD-bin-ubuntu-cuda-13.5-x64.tar.gz
RUNTIME=cudart-llama-$BUILD-bin-ubuntu-cuda-13.5-x64.tar.gz

mkdir -p "$WORK/download" "$WORK/engine" "$WORK/logs"
cd "$WORK/download"
for archive in "$ENGINE" "$RUNTIME"; do
    [ -f "$archive" ] || curl -sSL -o "$archive" "$BASE/$archive"
done
# The checksums GitHub published for build b13368.
sha256sum -c - <<EOF
5e02a5c20816617e12a1a80bccb28adb796effd60a277280bedece458d7f3ebd  $ENGINE
23b3f4a151e762dc15690450a4504b6d0e32cce441a6b6fbe9ae9c5cb3cb875d  $RUNTIME
EOF
tar -xzf "$ENGINE" -C "$WORK/engine"
tar -xzf "$RUNTIME" -C "$WORK/engine"
# The CUDA runtime goes beside libggml-cuda.so, whose RUNPATH is $ORIGIN.
cp "$WORK"/engine/cudart-llama-$BUILD-bin-ubuntu-cuda-13.5-x64/*.so.* "$WORK/engine/llama-$BUILD/"
SERVER="$WORK/engine/llama-$BUILD"

"$SERVER/llama-server" --list-devices
cd "$(dirname "$0")"
cargo build --release
SPIKE=./target/release/llama-server-spike
export SPIKE_LOGS="$WORK/logs"
{
    $SPIKE info "$SERVER" "$MODEL" -- -lv 4
    $SPIKE stream "$SERVER" "$MODEL" "Write a haiku about the sea." - 128
    $SPIKE cancel "$SERVER" "$MODEL"
    $SPIKE cache "$SERVER" "$MODEL"
    if [ -n "$REASONING" ]; then
        $SPIKE models "$SERVER" "$REASONING"
        $SPIKE control "$SERVER" "$REASONING"
    fi
} 2>&1 | tee "$WORK/cuda-results.txt"
grep -hE 'fit|offloaded|projected|device memory|CUDA0' "$WORK"/logs/info-*.log | tee -a "$WORK/cuda-results.txt"
