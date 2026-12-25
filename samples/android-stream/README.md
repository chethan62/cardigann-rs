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
# 1. native library (needs the Android NDK; cargo-ndk makes it one command)
export ANDROID_NDK_HOME=$HOME/Android/Sdk/ndk/27.0.12077973
./build-native.sh        # uses cargo ndk -t arm64-v8a if installed, else cargo build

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

The **Extra link** field (`defId=url`) adds a candidate link for one
definition before its own `links:` — e.g. `magnetissimo=http://127.0.0.1:3333/torznab`
points the localhost-only Magnetissimo definition at a bitmagnet Torznab feed
(on USB: `adb reverse tcp:3333 tcp:3333`). The engine's `addLink` call does the
rest; `rows` come back from the Torznab RSS (`rss > channel > item`).

The **FlareSolverr URL** field rebuilds the `Cardigann` handle with that solver
URL (empty = off), so the 403/challenge sites return rows. Over USB you can
reach a solver running on the dev machine without touching Wi-Fi or firewall:
`adb reverse tcp:8191 tcp:8191` and enter `http://127.0.0.1:8191`. Per-definition
timeout is 20 s — a cold FlareSolverr solve takes ~13 s (12 s timed out).
Events are logged under tag `CardigannSample`.

Byparr (FlareSolverr-compatible API, stealth browser) also works through the
same field: `http://127.0.0.1:8291` with `adb reverse tcp:8291 tcp:8291` for a
Byparr container on `:8291`. For Cloudflare-blocked hosts (magnetcat, 52bt,
torrentbyte) put a small adapter in front of Byparr that adds
`X-Proxy-Server: socks5://127.0.0.1:9050` and raises `maxTimeout` (Tor solves
take ~30–50 s; the engine waits `timeout + 90 s` for the solver HTTP reply).
With the adapter on `:8292`: `adb reverse tcp:8291 tcp:8292` and enter
`http://127.0.0.1:8291` — magnetcat and 52bt then return 20 rows each.

The app syncs definitions into `filesDir/cardigann/definitions` on first
launch; it needs internet (use your own Wi-Fi; the phone-testing host rule
about `localhost` applies to the dev machine, not to the device).
