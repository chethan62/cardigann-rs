#!/bin/sh
# Build libcardigann.so for Android arm64 and drop it where the app looks.
set -e
cd "$(dirname "$0")"
HERE=$(pwd)
# cargo ndk (installed) fills in CC/AR/linker from ANDROID_NDK_HOME.
if command -v cargo-ndk >/dev/null 2>&1 || cargo ndk --version >/dev/null 2>&1; then
  (cd ../.. && cargo ndk -t arm64-v8a build --release --features jni "$@")
else
  (cd ../.. && cargo build --release --features jni --target aarch64-linux-android "$@")
fi
mkdir -p app/src/main/jniLibs/arm64-v8a
cp ../../target/aarch64-linux-android/release/libcardigann.so app/src/main/jniLibs/arm64-v8a/
echo "installed app/src/main/jniLibs/arm64-v8a/libcardigann.so"
