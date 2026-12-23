#!/bin/sh
# Build libcardigann.so for Android arm64 and drop it where the app looks.
set -e
cd "$(dirname "$0")"
HERE=$(pwd)
(cd ../.. && cargo build --release --features jni --target aarch64-linux-android "$@")
mkdir -p app/src/main/jniLibs/arm64-v8a
cp ../../target/aarch64-linux-android/release/libcardigann.so app/src/main/jniLibs/arm64-v8a/
echo "installed app/src/main/jniLibs/arm64-v8a/libcardigann.so"
