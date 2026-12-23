# cardigann-rs

Clean-room **Cardigann** (Jackett YAML) engine for public indexers — one Rust
library with a CLI and an HTTP server, so it drops into an app, a shell script
or a Docker Compose stack.

One engine, three surfaces: **library** (Rust), **CLI** (`cardigann`), **HTTP
JSON server** (`cardigann-server`, Docker image). All three share the same
core; pick the lightest one that fits.

> Definitions are GPL-2.0 content from [Jackett](https://github.com/Jackett/Jackett)
> and are **fetched at runtime** into `~/.local/share/cardigann/definitions`
> (or `CARDIGANN_DIR`) — never bundled — so this crate stays MIT.

## Contents
[Quick start](#quick-start) · [Library](#library) · [CLI](#cli) · [HTTP / Docker](#http--docker) · [Config](#config) · [Supported subset](#supported-subset) · [Architecture](#architecture)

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

Tests are fixture-driven (`tests/fixtures/cardigann/`: TPB, 1337x, YTS,
magnetissimo, 52bt + saved search pages) — no network needed.

## License

MIT (this crate). Jackett definitions fetched at runtime remain GPL-2.0.
