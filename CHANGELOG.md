# Changelog

## [Unreleased]

### Fixed

- **Android default definitions directory:** `dirs::data_local_dir()` is `None`
  on Android, so `default_defs_dir()` fell back to `./cardigann/definitions`
  against the unwritable `/` cwd (empty catalogue, `sync` unable to save). On
  Android it now derives the package from `/proc/self/cmdline` and uses
  `/data/user/0/<pkg>/files/cardigann/definitions`; explicit paths still win.

### Docs

- README: default definitions-dir resolution on Android.

## [0.3.0] - 2026-12-27

### Fixed
- Android TLS: `util::client_builder` now installs bundled Mozilla roots
  (`webpki-root-certs`, Android-only dep) because reqwest's
  rustls-platform-verifier has no cert store on Android without a
  JVM/keystore integration (`tls_certs_only`, same as TorrentX). Before this,
  `sync`/search on the phone failed TLS silently.

### Added
- **Per-definition enable/disable**: `Config.disabled: BTreeSet<String>` ids are
  skipped by `search_all` / `search_all_stream` (single-id `search` still
  runs one); C ABI `cardigann_set_disabled(client, def_id, disabled)`.
- **Per-definition `settings:` overrides**: `Config.config: def_id -> key ->
  value` overrides a definition's `settings:` defaults in `{{ .Config.x }}`
  (empty value masks the default); C ABI `cardigann_set_config(client,
  def_id, key, value)` (NULL value removes the override). New
  `Client::definitions()` / `cardigann_definitions(client)` return a JSON
  catalogue (`[{id, name, description, language, categories, settings:[{name,
  type, label, default, options}]}]`) so an embedder can render a settings
  form for every public definition.
- Sample: clearing the query mid-session also falls back to `ubuntu` immediately — on focus loss and when Stream search is tapped with a blank box (verified on device: clear query, tap Stream search → field refilled `ubuntu`, 1337x rows returned).
- Sample: a cleared/saved-empty query falls back to the `ubuntu` default on launch (empty query can't search), so clearing all fields resets to the default form. Verified on device: saved values (`ubuntu` / `1337x` / `http://127.0.0.1:8191`) drive the actual request after restart — FlareSolverr log shows `https://1337x.to/sort-search/ubuntu/time/desc/1/` with `maxTimeout: 20000`.
- Sample: query, definition id and FlareSolverr URL are persisted in `SharedPreferences` (`cardigann/{query,def_id,flaresolverr_url}`), saved in `onPause`, restored on launch — verified on device across force-stop + relaunch (`ubuntu` / `1337x` / `http://127.0.0.1:8191` all restored).
- Sample: optional **FlareSolverr URL** field (rebuilds the engine handle;
  empty = off), 20 s per-definition timeout (cold solver solve ≈ 13 s), and
  `CardigannSample` logcat lines for rows/failed/done events.
- Verified on the OnePlus 13R via `adb reverse tcp:8191`: def id `1337x`,
  solver `http://127.0.0.1:8191` → `done — 1 definitions, 1 with rows`, the
  1337x row rendered after the solver solved the challenge.
- Verified the Android streaming sample on a OnePlus 13R over adb: sync →
  593 definitions, Stream search → `done — 79 definitions, 50 with rows`,
  rows render per definition (magnet URIs included).
- Kotlin streaming as a coroutine `Flow`: `Cardigann.searchStreamFlow(...)`
  emits `CardigannEvent.Rows(defId, rowsJson)` / `Failed(defId, error)` per
  definition then `Done` (`callbackFlow`; needs `kotlinx-coroutines-core`).
- `samples/android-stream/`: Gradle Android sample app calling the JNI
  streaming API (programmatic `MainActivity`, `:cardigann` library module at
  `android/`, `build-native.sh`, APK verified to bundle
  `lib/arm64-v8a/libcardigann.so`).
- `Cardigann.version()` is `@JvmStatic`; wrapper ships as an Android library
  module (`android/build.gradle.kts`, AGP 9 built-in Kotlin).

## [0.2.0] - 2026-12-23

### Added
- **Streaming search**: `Client::search_all_stream(keywords, cat, &cancel, &emit)`
  emits `(def_id, result)` as each runnable definition finishes (same 12-way
  chunking as `search_all`; cancel flag checked between definitions).
- **C ABI streaming**: `cardigann_search_stream(c, def_id, query, cat, cb, user_data)`
  returns a `CardigannRequest*` immediately and calls `cb(def_id, rows_json,
  error, done, ud)` on a worker thread — per definition, then a final
  `done = 1`; `cardigann_request_cancel()` stops before the next definition,
  `cardigann_request_free()` joins the worker and frees the handle.
- **Kotlin / Android (JNI)**: `src/jni_bridge.rs` behind the `jni` feature
  (optional `jni` dependency). Every `native*` method delegates to the same
  `cardigann_*` C ABI functions, so Kotlin runs on the exact surface C and
  C++ embedders use. Kotlin wrapper `android/.../Cardigann.kt` (`Cardigann`,
  `CardigannRequest`, `CardigannCallback`), plus a JVM smoke test that mirrors
  the Kotlin native-method shape (`tests/jni/`).
- `examples/c_demo.c` demonstrates the streaming callback (`... stream <def>`).

## [0.1.0] - 2026-12-23

### Added
- Extracted from TorrentX as a standalone crate: clean-room Cardigann engine
  (`type: public` definitions), definitions sync/audit, template subset,
  HTML/JSON/XML extraction, filter subset, FlareSolverr fallback, cookie-primed
  retry, rotating-mirror resolver (52bt), link fallback and per-definition
  link overrides.
- Public API: `Client` / `Config` (`search`, `search_all`, `sync`, `audit`,
  `runnable_ids`, `definition`).
- `cardigann` CLI (`search`, `audit`, `sync`, `list`) and `cardigann-server`
  HTTP JSON API for non-Rust apps and Docker.
- Dockerfile (multi-stage, distroless-style runtime) and CI workflow.
- 29 unit/fixture tests covering templates, filters, extraction, solver
  fallbacks, 52bt mirror rotation and the audit.
- **C ABI** (`src/ffi.rs`, `include/cardigann.h`) for in-process embedding from
  C/C++/Go/Python: `cardigann_client_new/free`, `search`, `search_all`,
  `audit`, `runnable_ids`, `sync`, `add_link`, `string_free`, `last_error`,
  `version`; crate builds `cdylib` + `staticlib` alongside `rlib`.
  Example: `examples/c_demo.c`. Panic-safe, NULL-checking, thread-local
  error string.

### Notes
- Jackett definition YAMLs are GPL-2.0 content; they are fetched at runtime
  from Jackett's GitHub repository and never bundled in this MIT crate.
