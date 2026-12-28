//! Kotlin / Android JNI bridge (`--features jni`).
//!
//! One-to-one with `include/cardigann.h`: every `native*` method converts its
//! arguments and calls the same `extern "C"` functions the C ABI exposes, so
//! Kotlin runs on exactly the surface C/C++ embedders do.
//!
//! Kotlin side: `android/src/main/kotlin/org/chethan/cardigann/Cardigann.kt`.
//! JNI symbol names follow the JVM convention and assume the class
//! `org.chethan.cardigann.CardigannNative` with instance methods (a Kotlin
//! `object`).

use crate::ffi;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JObject, JString, JValue};
use jni::refs::Reference as _;
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use std::ffi::{CStr, CString, c_char, c_void};

/// Error handed to `ThrowRuntimeExAndDefault` → Java `RuntimeException`.
#[derive(Debug)]
struct Failure(String);

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Failure {}
impl From<jni::errors::Error> for Failure {
    fn from(e: jni::errors::Error) -> Self {
        Failure(e.to_string())
    }
}

type JResult<T> = Result<T, Failure>;

fn from_c(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: pointers come from the C ABI / valid CStrings in this module.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn last_error() -> String {
    let s = from_c(ffi::cardigann_last_error());
    if s.is_empty() {
        "cardigann: unknown error".into()
    } else {
        s
    }
}

/// `None` for a Java NULL string.
fn opt_java_string(s: &JString) -> JResult<Option<String>> {
    if s.is_null() {
        return Ok(None);
    }
    Ok(Some(s.to_string()))
}

fn req_java_string(s: &JString, what: &str) -> JResult<String> {
    opt_java_string(s)?.ok_or_else(|| Failure(format!("cardigann: missing {what}")))
}

fn to_c_opt(s: Option<&str>) -> Option<CString> {
    s.map(|v| CString::new(v).unwrap_or_default())
}

fn c_ptr(c: &Option<CString>) -> *const c_char {
    c.as_ref().map_or(std::ptr::null(), |v| v.as_ptr())
}

fn as_client(p: jlong) -> *mut ffi::CardigannClient {
    p as usize as *mut ffi::CardigannClient
}

/// Take ownership of a JSON string returned by the C ABI.
fn take_json(p: *mut c_char) -> JResult<String> {
    if p.is_null() {
        return Err(Failure(last_error()));
    }
    let s = from_c(p);
    ffi::cardigann_string_free(p);
    Ok(s)
}

fn jstring<'a>(env: &mut Env<'a>, text: &str) -> JResult<JString<'a>> {
    JString::from_str(env, text).map_err(Failure::from)
}

fn jstring_opt<'a>(
    env: &mut Env<'a>,
    v: &Option<String>,
) -> Result<JString<'a>, jni::errors::Error> {
    match v {
        Some(t) => JString::from_str(env, t),
        None => Ok(JString::default()),
    }
}

/// Per-request context for a streamed search: the VM and a global ref to the
/// Kotlin callback object.
struct StreamCtx {
    vm: jni::JavaVM,
    cb: Global<JObject<'static>>,
}

/// Owned by a Java request handle: the C request plus the callback context
/// (freed after the worker has been joined).
struct JniRequest {
    req: *mut ffi::CardigannRequest,
    ctx: *mut StreamCtx,
}

unsafe extern "C" fn on_rows(
    def_id: *const c_char,
    rows_json: *const c_char,
    error: *const c_char,
    done: std::ffi::c_int,
    user_data: *mut c_void,
) {
    // SAFETY: user_data is the Box<StreamCtx> kept alive by the JniRequest.
    let ctx = unsafe { &*(user_data as *const StreamCtx) };
    let id = (!def_id.is_null()).then(|| from_c(def_id));
    let rows = (!rows_json.is_null()).then(|| from_c(rows_json));
    let err = (!error.is_null()).then(|| from_c(error));
    let _ = ctx
        .vm
        .attach_current_thread(|env| -> Result<(), jni::errors::Error> {
            let jd = jstring_opt(env, &id)?;
            let jr = jstring_opt(env, &rows)?;
            let je = jstring_opt(env, &err)?;
            env.call_method(
                ctx.cb.as_ref(),
                jni_str!("onRows"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    JValue::Object(jd.as_ref()),
                    JValue::Object(jr.as_ref()),
                    JValue::Object(je.as_ref()),
                    JValue::Bool(done != 0),
                ],
            )?;
            Ok(())
        });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeVersion<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            jstring(env, &from_c(ffi::cardigann_version()))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeLastError<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            jstring(env, &from_c(ffi::cardigann_last_error()))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeClientNew<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    defs_dir: JString<'caller>,
    fs_url: JString<'caller>,
    timeout_secs: jlong,
) -> jlong {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jlong> {
            let d = opt_java_string(&defs_dir)?;
            let f = opt_java_string(&fs_url)?;
            let cd = to_c_opt(d.as_deref());
            let cf = to_c_opt(f.as_deref());
            let p = ffi::cardigann_client_new(c_ptr(&cd), c_ptr(&cf), timeout_secs.max(0) as u64);
            Ok(p as usize as jlong)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeClientFree<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
) {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<()> {
            ffi::cardigann_client_free(as_client(handle));
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeAddLink<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    url: JString<'caller>,
) -> jint {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jint> {
            let id = req_java_string(&def_id, "defId")?;
            let u = req_java_string(&url, "url")?;
            let (ci, cu) = (to_c_opt(Some(&id)), to_c_opt(Some(&u)));
            Ok(ffi::cardigann_add_link(
                as_client(handle),
                c_ptr(&ci),
                c_ptr(&cu),
            ))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeRemoveLink<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    url: JString<'caller>,
) -> jint {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jint> {
            let id = req_java_string(&def_id, "defId")?;
            let u = req_java_string(&url, "url")?;
            let (ci, cu) = (to_c_opt(Some(&id)), to_c_opt(Some(&u)));
            Ok(ffi::cardigann_remove_link(
                as_client(handle),
                c_ptr(&ci),
                c_ptr(&cu),
            ))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSetConfig<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    key: JString<'caller>,
    value: JString<'caller>,
) -> jint {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jint> {
            let id = req_java_string(&def_id, "defId")?;
            let k = req_java_string(&key, "key")?;
            // Java null removes the override; "" masks the definition default.
            let v = opt_java_string(&value)?;
            let (ci, ck, cv) = (
                to_c_opt(Some(&id)),
                to_c_opt(Some(&k)),
                to_c_opt(v.as_deref()),
            );
            Ok(ffi::cardigann_set_config(
                as_client(handle),
                c_ptr(&ci),
                c_ptr(&ck),
                c_ptr(&cv),
            ))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSetDisabled<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    disabled: jboolean,
) -> jint {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jint> {
            let id = req_java_string(&def_id, "defId")?;
            let ci = to_c_opt(Some(&id));
            Ok(ffi::cardigann_set_disabled(
                as_client(handle),
                c_ptr(&ci),
                disabled as jint,
            ))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeDefinitions<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            let json = take_json(ffi::cardigann_definitions(as_client(handle)))?;
            jstring(env, &json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSync<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    force: jboolean,
) -> jint {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<jint> {
            Ok(ffi::cardigann_sync(as_client(handle), force as jint))
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSearch<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    query: JString<'caller>,
    cat: JString<'caller>,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            let id = opt_java_string(&def_id)?;
            let q = req_java_string(&query, "query")?;
            let ct = opt_java_string(&cat)?;
            let (ci, cq, cc) = (
                to_c_opt(id.as_deref()),
                to_c_opt(Some(&q)),
                to_c_opt(ct.as_deref()),
            );
            let rows = take_json(ffi::cardigann_search(
                as_client(handle),
                c_ptr(&ci),
                c_ptr(&cq),
                c_ptr(&cc),
            ))?;
            jstring(env, &rows)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSearchAll<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    query: JString<'caller>,
    cat: JString<'caller>,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            let q = req_java_string(&query, "query")?;
            let ct = opt_java_string(&cat)?;
            let (cq, cc) = (to_c_opt(Some(&q)), to_c_opt(ct.as_deref()));
            let rows = take_json(ffi::cardigann_search_all(
                as_client(handle),
                c_ptr(&cq),
                c_ptr(&cc),
            ))?;
            jstring(env, &rows)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeAudit<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            let json = take_json(ffi::cardigann_audit(as_client(handle)))?;
            jstring(env, &json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeRunnableIds<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
) -> JString<'caller> {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<JString<'caller>> {
            let json = take_json(ffi::cardigann_runnable_ids(as_client(handle)))?;
            jstring(env, &json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeSearchStream<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    handle: jlong,
    def_id: JString<'caller>,
    query: JString<'caller>,
    cat: JString<'caller>,
    callback: JObject<'caller>,
) -> jlong {
    unowned_env
        .with_env(|env: &mut Env<'caller>| -> JResult<jlong> {
            let id = opt_java_string(&def_id)?;
            let q = req_java_string(&query, "query")?;
            let ct = opt_java_string(&cat)?;
            if callback.is_null() {
                return Err(Failure("cardigann: missing callback".into()));
            }
            let vm = env.get_java_vm()?;
            let cb = env.new_global_ref(&callback)?;
            let ctx = Box::into_raw(Box::new(StreamCtx { vm, cb }));
            let (ci, cq, cc) = (
                to_c_opt(id.as_deref()),
                to_c_opt(Some(&q)),
                to_c_opt(ct.as_deref()),
            );
            let req = ffi::cardigann_search_stream(
                as_client(handle),
                c_ptr(&ci),
                c_ptr(&cq),
                c_ptr(&cc),
                Some(on_rows),
                ctx as *mut c_void,
            );
            if req.is_null() {
                // SAFETY: we just created this Box and never handed it out.
                drop(unsafe { Box::from_raw(ctx) });
                return Err(Failure(last_error()));
            }
            Ok(Box::into_raw(Box::new(JniRequest { req, ctx })) as usize as jlong)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeRequestCancel<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    req: jlong,
) {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<()> {
            if req != 0 {
                // SAFETY: handle comes from nativeSearchStream and is live.
                let r = req as usize as *mut JniRequest;
                ffi::cardigann_request_cancel(unsafe { (*r).req });
            }
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chethan_cardigann_CardigannNative_nativeRequestFree<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    req: jlong,
) {
    unowned_env
        .with_env(|_env: &mut Env<'caller>| -> JResult<()> {
            if req != 0 {
                // SAFETY: handle comes from nativeSearchStream and is freed once.
                let b = unsafe { Box::from_raw(req as usize as *mut JniRequest) };
                ffi::cardigann_request_free(b.req);
                // SAFETY: the worker is joined, on_rows cannot run again.
                drop(unsafe { Box::from_raw(b.ctx) });
            }
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}
