# cardigann Android streaming sample

Minimal Android app that streams a search through the `cardigann-rs` JNI
bridge and appends rows per definition as they arrive.

- `app/src/main/java/org/chethan/cardigann/sample/MainActivity.kt` — the whole
  UI, built programmatically: query + definition-id fields, a **Stream search**
  button, and a log that fills in as `Cardigann.searchStreamFlow(...)` emits
  `CardigannEvent.Rows` / `Failed` / `Done` events.
- `:cardigann` library module = `../../android` (`Cardigann.kt`,
  `CardigannFlow.kt`, `build.gradle.kts`).
- `build-native.sh` builds `libcardigann.so` for arm64 and drops it in
  `app/src/main/jniLibs/arm64-v8a/` (not committed).

## Build

```bash
# 1. native library (needs the Android NDK + rust target aarch64-linux-android)
export ANDROID_NDK_HOME=$HOME/Android/Sdk/ndk/27.0.12077973
export CC_aarch64_linux_android=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang
export AR_aarch64_linux_android=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
./build-native.sh

# 2. APK (JDK 17+, Android SDK; AGP 9.x with built-in Kotlin)
echo "sdk.dir=$HOME/Android/Sdk" > local.properties
./gradlew :app:assembleDebug        # → app/build/outputs/apk/debug/app-debug.apk
./gradlew :app:installDebug         # with a device/emulator attached
```

Verified here: `:cardigann:compileDebugKotlin` + `:app:compileDebugKotlin`
compile, `:app:assembleDebug` produces a 15 MB APK containing
`classes.dex` and `lib/arm64-v8a/libcardigann.so` (13.5 MB, 13 `Java_…` JNI
symbols). No device was attached, so the APK was not launched; the same JNI
symbols + the compiled Kotlin `Cardigann` class were exercised on the JVM with
the desktop `.so` (`searchStream` → rows, then `done`).

The **FlareSolverr URL** field rebuilds the `Cardigann` handle with that solver
URL (empty = off), so the 403/challenge sites return rows. Over USB you can
reach a solver running on the dev machine without touching Wi-Fi or firewall:
`adb reverse tcp:8191 tcp:8191` and enter `http://127.0.0.1:8191`. Per-definition
timeout is 20 s — a cold FlareSolverr solve takes ~13 s (12 s timed out).
Events are logged under tag `CardigannSample`.

The app syncs definitions into `filesDir/cardigann/definitions` on first
launch; it needs internet (use your own Wi-Fi; the phone-testing host rule
about `localhost` applies to the dev machine, not to the device).
