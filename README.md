# cardigann-rs

[![CI](https://github.com/chethan62/cardigann-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/chethan62/cardigann-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/chethan62/cardigann-rs)](https://github.com/chethan62/cardigann-rs/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Docker Pulls](https://img.shields.io/docker/pulls/chethan62/cardigann-rs)](https://hub.docker.com/r/chethan62/cardigann-rs)
[![Rust 2024](https://img.shields.io/badge/rust-2024-orange.svg)](https://www.rust-lang.org)

Clean-room **Cardigann** (Jackett YAML) engine for public indexers — one Rust
library with a CLI and an HTTP server, so it drops into an app, a shell script
or a Docker Compose stack.

One engine, three surfaces: **library** (Rust), **CLI** (`cardigann`), **HTTP
JSON server** (`cardigann-server`, Docker image). All three share the same
core; pick the lightest one that fits.

> Definitions are GPL-2.0 content from [Jackett](https://github.com/Jackett/Jackett)
> and are **fetched at runtime** into `~/.local/share/cardigann/definitions`
> (or `CARDIGANN_DIR`) — never bundled or redistributed — so this crate's own
> code stays MIT. The downloaded YAML files remain GPL-2.0.

## Contents
[Quick start](#quick-start) · [Library](#library) · [CLI](#cli) · [HTTP / Docker](#http--docker) · [C ABI](#c-abi) · [Kotlin / Android](#kotlin--android) · [Config](#config) · [Supported subset](#supported-subset) · [Architecture](#architecture)

## Quick start

```bash
cargo run -- search ubuntu --id thepiratebay        # one definition
cargo run -- search ubuntu --json                   # all runnable definitions
cargo run -- audit                                  # coverage report
```

```rust
// Cargo.toml: cardigann-rs = { git = "https://github.com/chethan62/cardigann-rs" }
use cardigann::{Client, Config};

let cx = Client::new(Config::from_env());
let rows = cx.search("thepiratebay", "ubuntu", "All")?;   // or cx.search_all(...)
for r in rows { println!("{} {}", r.seeders.unwrap_or(0), r.title); }
```

```bash
docker run --rm -p 8080:8080 -v cardigann-data:/data chethan62/cardigann-rs
curl 'localhost:8080/search?q=matrix&id=yts&limit=3'
```

## Library

`cardigann` is the crate name; `cardigann-rs` the package.

| API | What it does |
|---|---|
| `Client::new(Config)` / `Client::from_env()` | build the engine handle (one pooled HTTP client) |
| `client.search(id, query, cat)` | one definition end to end (`cat` = `"All"`, `"Movies"`, `"TV"`, …) |
| `client.search_all(query, cat)` | fan out over every runnable definition (12 threads) |
| `client.search_all_stream(query, cat, &cancel, &emit)` | streaming fan-out: `emit(def_id, result)` per definition as it finishes, cancel flag checked between definitions |
| `client.sync(force)` | fetch/refresh definitions from Jackett's GitHub (daily cache) |
| `client.audit()` | `Audit { total, public, private, runnable, defs, errors }` |
| `client.runnable_ids()` | ids whose audit is clean |
| `client.definition(id)` | the parsed YAML (as `serde_json::Value`) |

Row type: `Torrent { title, tracker, category_desc, size, seeders, peers,
publish_date, magnet_uri, link, details, also_on }` (serde `Serialize`/`Deserialize`).
Errors are plain `String`s naming the definition and the failure.

## CLI

```
cardigann search <query> [--id <def>] [--cat <name>] [--json] [--timeout <s>] [--dir <dir>] [--flaresolverr <url>]
cardigann audit [--json] [--refresh] [--dir <dir>]
cardigann sync [--force] [--dir <dir>]
cardigann list
```

`--json` prints one array of rows; without it, a TSV table (`title`, size,
seeders, tracker) with a row count on stderr. `audit` lists every blocked
public definition and the unsupported feature counts.

## HTTP / Docker

`cardigann-server` exposes the engine as JSON (CORS `*`, thread per request):

| Route | Response |
|---|---|
| `GET /health` | `{"status":"ok","definitions":N}` |
| `GET /definitions` | `{"count":N,"ids":[...]}` |
| `GET /audit` | `Audit` |
| `POST /sync` | `{"definitions":N}` (force refresh) |
| `GET /search?q=&id=&cat=&limit=` | `{"query","id","cat","count","rows":[...]}` |

`id` omitted ⇒ `search_all`. Build the image (`docker build -t cardigann-rs .`)
or run the binary directly: `CARDIGANN_PORT=8080 cardigann-server`. The
definitions cache lives in the `/data` volume.

## C ABI

`cargo build --release` emits `libcardigann.so` (cdylib) and `libcardigann.a`
(staticlib) plus `include/cardigann.h`. Worked example: `examples/c_demo.c`
(`cc examples/c_demo.c -Iinclude -Ltarget/release -lcardigann -o c_demo`).

```c
CardigannClient *c = cardigann_client_new(defs_dir, flaresolverr_url, 15);
char *rows = cardigann_search(c, "thepiratebay", "ubuntu", NULL); // JSON array
if (!rows) fprintf(stderr, "%s\n", cardigann_last_error());
cardigann_string_free(rows);
cardigann_client_free(c);
```

| Function | Returns |
|---|---|
| `cardigann_client_new(defs_dir, flaresolverr_url, timeout_secs)` | handle, or NULL (`defs_dir`/url may be NULL = defaults; timeout 0 = 15 s) |
| `cardigann_client_free(c)` | — |
| `cardigann_add_link(c, def_id, url)` | 0 / -1 (extra link tried before the definition's own, e.g. magnetissimo → bitmagnet) |
| `cardigann_remove_link(c, def_id, url)` | 0 / -1 (remove an extra link; idempotent; applies to the live client) |
| `cardigann_set_config(c, def_id, key, value)` | 0 / -1 — per-definition `settings:` override (`{{ .Config.<key> }}`); `value` NULL removes the override, `""` masks the default |
| `cardigann_set_disabled(c, def_id, disabled)` | 0 / -1 — exclude (`disabled != 0`) or include a definition in `search_all` / the streaming search; single-id `search` still runs it |
| `cardigann_definitions(c)` | JSON catalogue `[{id, name, description, language, categories, settings:[{name, type, label, default, options}]}]` for a settings UI |
| `cardigann_sync(c, force)` | definitions on disk / -1 |
| `cardigann_search(c, def_id, query, cat)` | JSON array of rows (NULL on error; `def_id` NULL = `search_all`; `cat` NULL = "All") |
| `cardigann_search_all(c, query, cat)` | JSON array of rows |
| `cardigann_audit(c)` | JSON `Audit` |
| `cardigann_runnable_ids(c)` | JSON array of ids |
| `cardigann_search_stream(c, def_id, query, cat, cb, user_data)` | `CardigannRequest*` (NULL on error); `cb(def_id, rows_json, error, done, ud)` runs on a worker thread — once per definition (`done=0`) then once with `done=1`; `def_id` NULL streams all |
| `cardigann_request_cancel(req)` | ask the worker to stop before the next definition |
| `cardigann_request_free(req)` | join the worker and free the request (no callback runs after it returns) |
| `cardigann_string_free(s)` | free a returned string |
| `cardigann_last_error()` | thread-local reason for the last NULL/-1, valid until the next call on that thread |
| `cardigann_version()` | version string |

Row JSON matches the `Torrent` struct. Every entry point is panic-safe (a panic
becomes an error string, never unwinds into C) and NULL-checks its pointers.

## Kotlin / Android

A ready-to-run Gradle sample app lives in
[`samples/android-stream/`](samples/android-stream/): one `MainActivity` that
streams a search through the JNI bridge (`Cardigann.searchStreamFlow`) and
appends rows as definitions finish. The Kotlin wrapper is also a plain Android
library module (`android/build.gradle.kts`, plugin `com.android.library`,
namespace `org.chethan.cardigann`), so an app can just depend on it.

`src/jni_bridge.rs` (feature `jni`) exposes the same `cardigann_*` C ABI functions
as JNI native methods on `org.chethan.cardigann.CardigannNative`; the Kotlin
wrapper is `android/src/main/kotlin/org/chethan/cardigann/Cardigann.kt`
(pure Kotlin, no Android dependency beyond `System.loadLibrary`).

```kotlin
val cx = Cardigann(defsDir = null, flaresolverrUrl = "http://127.0.0.1:8191", timeoutSecs = 15)
val rowsJson = cx.search("thepiratebay", "ubuntu")            // JSON array
cx.use {
    val req = it.searchStream(query = "ubuntu") { id, rows, err, done ->
        if (done) log("stream finished") else log("$id: ${rows ?: err}")
    }
    req.use { /* req.cancel() to stop early */ }               // close() joins the worker
}
```

```bash
# Android arm64 .so → app/src/main/jniLibs/arm64-v8a/libcardigann.so
cargo build --release --features jni --target aarch64-linux-android
# JVM smoke test of the very same JNI symbols (Java mirror in tests/jni/)
cargo build --release --features jni
javac -d /tmp/jnismoke tests/jni/org/chethan/cardigann/*.java
java -cp /tmp/jnismoke -Djava.library.path=target/release org.chethan.cardigann.JniSmoke <defs-dir>
```

Streaming is available two ways: `searchStream(callback)` (callback, no
dependencies) and `searchStreamFlow(query, …)` returning
`Flow<CardigannEvent>` (`Rows` / `Failed` / `Done`, needs
`kotlinx-coroutines-core`; leaving the collection cancels + joins the worker).
The callback is invoked on a worker thread; it stays valid until
`CardigannRequest.close()` returns.

On Android, reqwest's rustls-platform-verifier has no reachable cert store
(JVM/keystore integration), so `util::client_builder` uses bundled Mozilla
roots (`webpki-root-certs`, Android target only) — without that every HTTPS
handshake fails and `sync` writes nothing.

**On Android the default resolves to the app's private storage.** The default
(`defsDir = null`, `CARDIGANN_DIR` unset, `cardigann_client_new(NULL, ...)`,
`Config::default()`) uses `dirs::data_local_dir()`, which is `None` on Android
(no XDG dirs, cwd is `/`). Instead of that broken `./cardigann/definitions`
fallback, the crate reads the package name from `/proc/self/cmdline` and uses
`/data/user/0/<pkg>/files/cardigann/definitions`. Passing an explicit path
(for example `File(context.filesDir, "cardigann/definitions")`) still overrides
the default.

The wrapper is compiled here with Gradle/AGP 9 (built-in Kotlin — no
`org.jetbrains.kotlin.android` plugin): `:cardigann:compileDebugKotlin` and
`:app:assembleDebug` pass, the APK ships `lib/arm64-v8a/libcardigann.so`, and
the compiled Kotlin `Cardigann` class was run on the JVM against the desktop
`.so` (`search`, `searchStream` → rows + done).

## Config

| Env | Default | Meaning |
|---|---|---|
| `CARDIGANN_DIR` | `~/.local/share/cardigann/definitions` | definitions cache dir |
| `CARDIGANN_FLARESOLVERR_URL` | *(off)* | FlareSolverr base URL, e.g. `http://127.0.0.1:8191` |
| `CARDIGANN_TIMEOUT` | `15` | per-definition request budget (seconds) |
| `CARDIGANN_PORT` / `CARDIGANN_BIND` | `8080` / `0.0.0.0` | server listen address |

`Config::links` (not an env var) maps definition id → extra links tried before
the definition's own, e.g. `magnetissimo` → `http://127.0.0.1:3333/torznab`
(a local bitmagnet). Library callers set it on the `Config` struct.

<details><summary>Engine behaviours worth knowing</summary>

- **Link fallback**: a relative search path is tried against every `links:`
  entry in order; the site that answered becomes the base for detail URLs.
- **FlareSolverr**: used when a response is a Cloudflare challenge or the def
  is marked `info_flaresolverr`. Calls are serialised (one browser at a time).
  A Chrome error page or Cloudflare's 1020 "Access denied" page is an error,
  not zero rows.
- **Cookie-primed retry**: a plain 403/302 search is retried once after
  priming the session from `links[0]` (vsthouse-style sites).
- **Rotating mirrors** (52bt): the address page's inlined JS computes an
  8-char subdomain per 30-minute slot (FNV-1a 32 + xorshift32); the engine
  reproduces it and tries the live host first.
- **Category filter**: applied locally via `util::matches_cat` after the def's
  own category params.
</details>

## Supported subset

Only `type: public` definitions run; private login flows, Cloudflare cookies
beyond FlareSolverr and unsupported filters are reported by `audit` rather
than silently mis-parsed (`filter:x`, `tpl:x` names). The audit is the demand
tracker: add filters only for definitions users actually hit.

<details><summary>Module map (leaves first, no cycles)</summary>

```
util.rs     percent-encode/decode, magnet URIs, category buckets, HTTP builder
model.rs    Torrent, Audit, DefAudit
defs.rs     sync, audit, load, option defaults, category ids
tpl.rs      Go-template subset (.Keywords, .Config, if/else, join, range, …)
extract.rs  HTML/JSON/XML rows & fields + filter subset
engine.rs   fetch pipeline, solver fallback, mirror rotation, fan-out
lib.rs      Config + Client (public API)
bin/cardigann.rs         CLI
bin/cardigann-server.rs  HTTP JSON server
```
</details>

## Development

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests are fixture-driven (`tests/fixtures/cardigann/`: TPB, 1337x, YTS, 52bt +
saved search pages). The HTML/JSON bodies are committed; the GPL-2.0 YAML
definitions are downloaded on first run from Jackett at a pinned commit into
`target/cardigann-defs/` (override with `CARDIGANN_TEST_DEFS`), so no GPL content
is redistributed in this repo.

## License

MIT for this crate's code. Jackett's definition YAMLs are GPL-2.0 content: they
are fetched on demand and never committed, bundled, or redistributed here, so
copies on your machine stay under GPL-2.0.
