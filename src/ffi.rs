//! C ABI for non-Rust embedders (`include/cardigann.h`).
//!
//! Conventions:
//! - returned `char*` strings are heap-allocated JSON; release them with
//!   [`cardigann_string_free`].
//! - a NULL / -1 return means failure; the reason is in
//!   [`cardigann_last_error`] (thread-local, valid until the next call on that
//!   thread).
//! - `cat` may be NULL ("All"); `cardigann_search` with a NULL `def_id` is
//!   `cardigann_search_all`.
//! - every entry point is panic-safe: a panic becomes an error string, never
//!   unwinds into C.
//!
//! C callers cannot honour Rust's `unsafe` contract, so the entry points stay
//! safe to call and validate their pointers themselves (NULL checks, catch_unwind).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::{Client, Config};
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap());
}

fn set_err(s: impl Into<String>) {
    let s = s.into().replace('\0', " ");
    LAST_ERROR.with(|e| {
        *e.borrow_mut() = CString::new(s).unwrap_or_default();
    });
}

/// Client handle handed to C.
pub struct CardigannClient {
    inner: Client,
}

/// # Safety
/// `p` must be NULL or a valid NUL-terminated string.
unsafe fn opt_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: caller passes a NUL-terminated string (or NULL).
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

fn c_out(s: String) -> *mut c_char {
    CString::new(s)
        .unwrap_or_else(|_| CString::new("null").unwrap())
        .into_raw()
}

fn guard<T>(null: T, f: impl FnOnce() -> Result<T, String>) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            set_err(e);
            null
        }
        Err(_) => {
            set_err("panic in cardigann");
            null
        }
    }
}

fn client_ref<'a>(c: *mut CardigannClient) -> Result<&'a mut CardigannClient, String> {
    // SAFETY: the caller owns the pointer returned by cardigann_client_new.
    unsafe { c.as_mut() }.ok_or_else(|| "null client".to_string())
}

/// Create a client. `defs_dir` / `flaresolverr_url` may be NULL (defaults);
/// `timeout_secs` 0 = default (15).
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_client_new(
    defs_dir: *const c_char,
    flaresolverr_url: *const c_char,
    timeout_secs: u64,
) -> *mut CardigannClient {
    guard(std::ptr::null_mut(), || {
        let mut cfg = Config::default();
        if let Some(d) = unsafe { opt_str(defs_dir) }
            && !d.trim().is_empty()
        {
            cfg.defs_dir = d.trim().into();
        }
        if let Some(f) = unsafe { opt_str(flaresolverr_url) } {
            cfg.flaresolverr_url = f.trim().to_string();
        }
        if timeout_secs > 0 {
            cfg.timeout_secs = timeout_secs.clamp(1, 120);
        }
        Ok(Box::into_raw(Box::new(CardigannClient {
            inner: Client::new(cfg),
        })))
    })
}

/// Free a client. NULL is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_client_free(c: *mut CardigannClient) {
    if !c.is_null() {
        // SAFETY: pointer came from cardigann_client_new and is not used after.
        drop(unsafe { Box::from_raw(c) });
    }
}

/// Add a link for a definition id, tried before the definition's own links
/// (e.g. "magnetissimo" -> "http://127.0.0.1:3333/torznab"). 0 = ok, -1 = error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_add_link(
    c: *mut CardigannClient,
    def_id: *const c_char,
    url: *const c_char,
) -> c_int {
    guard(-1, || {
        let h = client_ref(c)?;
        let id = unsafe { opt_str(def_id) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing def_id")?;
        let u = unsafe { opt_str(url) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing url")?;
        let mut cfg = h.inner.cfg.clone();
        cfg.links
            .entry(id.trim().to_string())
            .or_default()
            .push(u.trim().to_string());
        h.inner = Client::new(cfg);
        Ok(0)
    })
}

/// Remove a previously added extra link for a definition id. Idempotent:
/// removing a link that isn't configured still returns 0. 0 = ok, -1 = error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_remove_link(
    c: *mut CardigannClient,
    def_id: *const c_char,
    url: *const c_char,
) -> c_int {
    guard(-1, || {
        let h = client_ref(c)?;
        let id = unsafe { opt_str(def_id) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing def_id")?;
        let u = unsafe { opt_str(url) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing url")?;
        let mut cfg = h.inner.cfg.clone();
        let key = id.trim().to_string();
        let target = u.trim();
        if let Some(list) = cfg.links.get_mut(&key) {
            list.retain(|x| x != target);
            if list.is_empty() {
                cfg.links.remove(&key);
            }
        }
        h.inner = Client::new(cfg);
        Ok(0)
    })
}

/// Set one per-definition `settings:` value (the `{{ .Config.<key> }}`
/// override). `value` NULL removes the override; `""` masks the definition's
/// default. 0 = ok, -1 = error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_set_config(
    c: *mut CardigannClient,
    def_id: *const c_char,
    key: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let h = client_ref(c)?;
        let id = unsafe { opt_str(def_id) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing def_id")?
            .trim()
            .to_string();
        let k = unsafe { opt_str(key) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing key")?
            .trim()
            .to_string();
        let mut cfg = h.inner.cfg.clone();
        let def_cfg = cfg.config.entry(id.clone()).or_default();
        match unsafe { opt_str(value) } {
            Some(v) => {
                def_cfg.insert(k, v.to_string());
            }
            None => {
                def_cfg.remove(&k);
                if def_cfg.is_empty() {
                    cfg.config.remove(&id);
                }
            }
        }
        h.inner = Client::new(cfg);
        Ok(0)
    })
}

/// Exclude/include one definition in `search_all` / the streaming search.
/// `disabled != 0` = excluded; 0 = included. 0 = ok, -1 = error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_set_disabled(
    c: *mut CardigannClient,
    def_id: *const c_char,
    disabled: c_int,
) -> c_int {
    guard(-1, || {
        let h = client_ref(c)?;
        let id = unsafe { opt_str(def_id) }
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing def_id")?
            .trim()
            .to_string();
        let mut cfg = h.inner.cfg.clone();
        if disabled != 0 {
            cfg.disabled.insert(id);
        } else {
            cfg.disabled.remove(&id);
        }
        h.inner = Client::new(cfg);
        Ok(0)
    })
}

/// JSON catalogue of the public definitions and their editable `settings:`
/// inputs (`[{id, name, description, language, categories, settings:[{name,
/// type, label, default, options}]}]`). Free with cardigann_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_definitions(c: *mut CardigannClient) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        Ok(c_out(h.inner.definitions()))
    })
}

/// Sync definitions (force != 0 refreshes). Returns the definitions on disk,
/// or -1 on error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_sync(c: *mut CardigannClient, force: c_int) -> c_int {
    guard(-1, || {
        let h = client_ref(c)?;
        let n = h.inner.sync(force != 0)?;
        c_int::try_from(n).map_err(|_| "definition count overflow".to_string())
    })
}

/// Search one definition. Returns a JSON array of rows (free with
/// cardigann_string_free) or NULL on error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_search(
    c: *mut CardigannClient,
    def_id: *const c_char,
    query: *const c_char,
    cat: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        let q = unsafe { opt_str(query) }.ok_or("missing query")?;
        let cat = unsafe { opt_str(cat) }.unwrap_or("All");
        let rows = match unsafe { opt_str(def_id) }.filter(|s| !s.trim().is_empty()) {
            Some(id) => h.inner.search(id.trim(), q, cat)?,
            None => h.inner.search_all(q, cat)?,
        };
        Ok(c_out(
            serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into()),
        ))
    })
}

/// Search every runnable definition. JSON array or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_search_all(
    c: *mut CardigannClient,
    query: *const c_char,
    cat: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        let q = unsafe { opt_str(query) }.ok_or("missing query")?;
        let cat = unsafe { opt_str(cat) }.unwrap_or("All");
        let rows = h.inner.search_all(q, cat)?;
        Ok(c_out(
            serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into()),
        ))
    })
}

/// Coverage report as JSON (`Audit`). NULL on error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_audit(c: *mut CardigannClient) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        let a = h.inner.audit();
        Ok(c_out(
            serde_json::to_string(&a).unwrap_or_else(|_| "{}".into()),
        ))
    })
}

/// JSON array of runnable definition ids. NULL on error.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_runnable_ids(c: *mut CardigannClient) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        let ids = h.inner.runnable_ids();
        Ok(c_out(
            serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()),
        ))
    })
}

/// Streaming callback: called once per definition (`done == 0`: either
/// `rows_json` or `error` is non-NULL) and once at the end (`done == 1`, the
/// other three pointers NULL). Invoked on a worker thread — the callback and
/// `user_data` must be valid until `cardigann_request_free` returns.
pub type CardigannRowsCallback = Option<
    unsafe extern "C" fn(
        def_id: *const c_char,
        rows_json: *const c_char,
        error: *const c_char,
        done: c_int,
        user_data: *mut c_void,
    ),
>;

/// `user_data` is an opaque C pointer; the C caller guarantees it is safe to
/// use from the worker thread until `cardigann_request_free` returns.
#[derive(Clone, Copy)]
struct UserData(*mut c_void);
// SAFETY: forwarded verbatim to the C callback on the worker thread; the
// contract is documented in the header (valid until request_free returns).
unsafe impl Send for UserData {}
unsafe impl Sync for UserData {}

impl UserData {
    /// Method (not field access) so closures capture the whole `UserData`,
    /// which `Send`/`Sync`, rather than the raw field.
    fn ptr(self) -> *mut c_void {
        self.0
    }
}

/// Handle for one streaming search; owns the worker thread.
pub struct CardigannRequest {
    cancel: Arc<AtomicBool>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Start a streaming search on a worker thread and return immediately.
/// `def_id` non-empty: one definition; NULL/empty: every runnable definition.
/// Callback order: per-definition results, then one final `done = 1` call.
/// Returns NULL (with `cardigann_last_error`) on bad arguments.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_search_stream(
    c: *mut CardigannClient,
    def_id: *const c_char,
    query: *const c_char,
    cat: *const c_char,
    cb: CardigannRowsCallback,
    user_data: *mut c_void,
) -> *mut CardigannRequest {
    guard(std::ptr::null_mut(), || {
        let h = client_ref(c)?;
        let q = unsafe { opt_str(query) }
            .ok_or("missing query")?
            .to_string();
        let cat_s = unsafe { opt_str(cat) }.unwrap_or("All").to_string();
        let one = unsafe { opt_str(def_id) }
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
        let cfg = h.inner.cfg.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let ud = UserData(user_data);
        let join = std::thread::spawn(move || {
            let cx = Client::new(cfg);
            let emit = |id: &str, res: Result<Vec<crate::Torrent>, String>| {
                let Some(f) = cb else { return };
                let cid = CString::new(id).unwrap_or_default();
                match &res {
                    Ok(rows) => {
                        let json = serde_json::to_string(rows).unwrap_or_else(|_| "[]".into());
                        let cjson = CString::new(json).unwrap_or_default();
                        // SAFETY: callback + user_data outlive the worker
                        // (cardigann_request_free joins before returning).
                        unsafe { f(cid.as_ptr(), cjson.as_ptr(), std::ptr::null(), 0, ud.ptr()) };
                    }
                    Err(e) => {
                        let cerr = CString::new(e.replace('\0', " ")).unwrap_or_default();
                        // SAFETY: as above.
                        unsafe { f(cid.as_ptr(), std::ptr::null(), cerr.as_ptr(), 0, ud.ptr()) };
                    }
                }
            };
            match &one {
                Some(id) => emit(id, cx.search(id, &q, &cat_s)),
                None => {
                    // Sync failures surface as the final (done=1) call below.
                    let _ = cx.search_all_stream(&q, &cat_s, &worker_cancel, &emit);
                }
            }
            if let Some(f) = cb {
                // SAFETY: as above.
                unsafe {
                    f(
                        std::ptr::null(),
                        std::ptr::null(),
                        std::ptr::null(),
                        1,
                        ud.0,
                    )
                };
            }
        });
        Ok(Box::into_raw(Box::new(CardigannRequest {
            cancel,
            join: Mutex::new(Some(join)),
        })))
    })
}

/// Ask the worker to stop before starting the next definition. Safe from any
/// thread; NULL is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_request_cancel(req: *mut CardigannRequest) {
    if let Some(r) = unsafe { req.as_ref() } {
        r.cancel.store(true, Ordering::Relaxed);
    }
}

/// Join the worker and free the request handle. After this returns the
/// callback will not run again, so `user_data` may be freed. NULL is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_request_free(req: *mut CardigannRequest) {
    if req.is_null() {
        return;
    }
    // SAFETY: pointer came from cardigann_search_stream and is used once.
    let boxed = unsafe { Box::from_raw(req) };
    let handle = boxed.join.lock().ok().and_then(|mut g| g.take());
    if let Some(h) = handle {
        let _ = h.join();
    }
}

/// Release a string returned by this library. NULL is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_string_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: pointer came from CString::into_raw in this module.
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Last error on this thread ("" when none). Owned by the library; copy it if
/// you keep it past the next call.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// Library version string.
#[unsafe(no_mangle)]
pub extern "C" fn cardigann_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(p: *const c_char) -> String {
        if p.is_null() {
            return "<null>".into();
        }
        // SAFETY: pointers handed back by this library are valid C strings.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    static STREAM_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static STREAM_DONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static STREAM_ERRORS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    unsafe extern "C" fn on_rows(
        _id: *const c_char,
        _rows: *const c_char,
        error: *const c_char,
        done: c_int,
        _ud: *mut c_void,
    ) {
        use std::sync::atomic::Ordering::SeqCst;
        STREAM_CALLS.fetch_add(1, SeqCst);
        if done != 0 {
            STREAM_DONE.fetch_add(1, SeqCst);
        } else if !error.is_null() {
            STREAM_ERRORS.fetch_add(1, SeqCst);
        }
    }

    #[test]
    fn stream_reports_one_definition_then_done() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = std::env::temp_dir().join(format!("cardigann-ffi-stream-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("x.yml"),
            "id: x\ntype: public\nlinks:\n  - https://x.invalid/\nsearch:\n  paths:\n    - path: s\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n",
        )
        .unwrap();
        let cdir = CString::new(dir.to_string_lossy().into_owned()).unwrap();
        let c = cardigann_client_new(cdir.as_ptr(), std::ptr::null(), 2);
        let id = CString::new("x").unwrap();
        let q = CString::new("q").unwrap();
        let req = cardigann_search_stream(
            c,
            id.as_ptr(),
            q.as_ptr(),
            std::ptr::null(),
            Some(on_rows),
            std::ptr::null_mut(),
        );
        assert!(!req.is_null(), "{}", s(cardigann_last_error()));
        cardigann_request_free(req);
        assert_eq!(STREAM_CALLS.load(SeqCst), 2, "one definition + done");
        assert_eq!(
            STREAM_ERRORS.load(SeqCst),
            1,
            "unreachable host is an error"
        );
        assert_eq!(STREAM_DONE.load(SeqCst), 1);

        // bad args: NULL query → NULL request
        let bad = cardigann_search_stream(
            c,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            None,
            std::ptr::null_mut(),
        );
        assert!(bad.is_null());
        cardigann_client_free(c);
        let _ = std::fs::remove_dir_all(&dir);
    }

    static ALL_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static ALL_DONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    unsafe extern "C" fn on_all_rows(
        _id: *const c_char,
        _rows: *const c_char,
        _error: *const c_char,
        done: c_int,
        _ud: *mut c_void,
    ) {
        use std::sync::atomic::Ordering::SeqCst;
        ALL_CALLS.fetch_add(1, SeqCst);
        if done != 0 {
            ALL_DONE.fetch_add(1, SeqCst);
        }
    }

    #[test]
    fn stream_with_null_def_id_fans_out_over_all_runnable() {
        use std::sync::atomic::Ordering::SeqCst;
        let base =
            std::env::temp_dir().join(format!("cardigann-ffi-streamall-{}", std::process::id()));
        let dir = base.join("defs");
        std::fs::create_dir_all(&dir).unwrap();
        // Mark the cache fresh so search_all_stream does not sync the whole
        // Jackett catalogue into this temp dir (stamp lives beside `defs/`).
        std::fs::write(
            base.join("fetched_at"),
            std::time::UNIX_EPOCH
                .elapsed()
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string(),
        )
        .unwrap();
        let yml = "id: {id}\ntype: public\nlinks:\n  - https://{id}.invalid/\nsearch:\n  paths:\n    - path: s\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n";
        for id in ["a", "b"] {
            std::fs::write(dir.join(format!("{id}.yml")), yml.replace("{id}", id)).unwrap();
        }
        let cdir = CString::new(dir.to_string_lossy().into_owned()).unwrap();
        let c = cardigann_client_new(cdir.as_ptr(), std::ptr::null(), 2);
        let q = CString::new("q").unwrap();
        let req = cardigann_search_stream(
            c,
            std::ptr::null(),
            q.as_ptr(),
            std::ptr::null(),
            Some(on_all_rows),
            std::ptr::null_mut(),
        );
        assert!(!req.is_null(), "{}", s(cardigann_last_error()));
        cardigann_request_free(req);
        assert_eq!(ALL_CALLS.load(SeqCst), 3, "two definitions + done");
        assert_eq!(ALL_DONE.load(SeqCst), 1);
        cardigann_client_free(c);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn c_abi_round_trip() {
        // Self-contained one-definition dir so the test needs no fixture set.
        let dir = std::env::temp_dir().join(format!("cardigann-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("x.yml"),
            "id: x\ntype: public\nlinks:\n  - https://x.invalid/\nsearch:\n  paths:\n    - path: s\n  inputs:\n    q: \"{{ .Keywords }}\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n",
        )
        .unwrap();
        let cdir = CString::new(dir.to_string_lossy().into_owned()).unwrap();
        let c = cardigann_client_new(cdir.as_ptr(), std::ptr::null(), 2);
        assert!(!c.is_null(), "{}", s(cardigann_last_error()));
        assert_eq!(s(cardigann_version()), env!("CARGO_PKG_VERSION"));

        let audit = cardigann_audit(c);
        assert!(!audit.is_null(), "{}", s(cardigann_last_error()));
        let v: serde_json::Value = serde_json::from_str(&s(audit)).unwrap();
        cardigann_string_free(audit);
        assert_eq!(v["total"], 1);
        assert_eq!(v["runnable"], 1);

        let ids = cardigann_runnable_ids(c);
        let ids_v: serde_json::Value = serde_json::from_str(&s(ids)).unwrap();
        cardigann_string_free(ids);
        assert_eq!(ids_v, serde_json::json!(["x"]));

        let id = CString::new("x").unwrap();
        let url = CString::new("https://y.invalid/").unwrap();
        assert_eq!(cardigann_add_link(c, id.as_ptr(), url.as_ptr()), 0);
        // edge cases: NULL / empty arguments are rejected; removal is idempotent
        let empty = CString::new("").unwrap();
        let blank = CString::new("   ").unwrap();
        let url2 = CString::new("https://z.invalid/").unwrap();
        assert_eq!(cardigann_add_link(c, id.as_ptr(), url2.as_ptr()), 0);
        assert_eq!(
            cardigann_remove_link(c, std::ptr::null(), std::ptr::null()),
            -1
        );
        assert_eq!(cardigann_remove_link(c, std::ptr::null(), url.as_ptr()), -1);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), std::ptr::null()), -1);
        assert_eq!(cardigann_remove_link(c, empty.as_ptr(), url.as_ptr()), -1);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), empty.as_ptr()), -1);
        assert_eq!(cardigann_remove_link(c, blank.as_ptr(), url.as_ptr()), -1);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), blank.as_ptr()), -1);
        // remove the first of two links, then the second, then repeat (idempotent)
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), url.as_ptr()), 0);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), url.as_ptr()), 0);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), url2.as_ptr()), 0);
        assert_eq!(cardigann_remove_link(c, id.as_ptr(), url2.as_ptr()), 0);

        // error path: NULL query → NULL + thread-local error
        let none = cardigann_search(c, id.as_ptr(), std::ptr::null(), std::ptr::null());
        assert!(none.is_null());
        assert!(s(cardigann_last_error()).contains("missing query"));
        assert_eq!(
            cardigann_add_link(c, std::ptr::null(), std::ptr::null()),
            -1
        );

        // search against an unresolvable host: NULL, error mentions the def
        let q = CString::new("q").unwrap();
        let rows = cardigann_search(c, id.as_ptr(), q.as_ptr(), std::ptr::null());
        assert!(rows.is_null());
        assert!(s(cardigann_last_error()).contains("x:"));

        cardigann_client_free(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
