# Changelog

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
