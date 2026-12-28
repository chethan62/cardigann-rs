package org.chethan.cardigann

/**
 * cardigann-rs — clean-room Cardigann (Jackett YAML) engine for public
 * indexers, driven through the `libcardigann` C ABI over JNI.
 *
 * Ship the native library with the app:
 * `cargo build --release --features jni --target aarch64-linux-android` and
 * copy `target/aarch64-linux-android/release/libcardigann.so` into
 * `app/src/main/jniLibs/arm64-v8a/`.
 *
 * All `search*` calls return JSON (`String`, same shape as the C ABI /
 * `include/cardigann.h`); parse with your JSON library of choice.
 */

/** Receives streamed batches. Called on a worker thread — post to the main
 * thread / a `Flow` if you touch UI state. `done = true` is the final call. */
fun interface CardigannCallback {
    fun onRows(defId: String?, rowsJson: String?, error: String?, done: Boolean)
}

/** Handle for a streaming search; [close] joins the worker thread. */
class CardigannRequest internal constructor(private val handle: Long) : AutoCloseable {
    /** Ask the worker to stop before starting the next definition. */
    fun cancel() = CardigannNative.nativeRequestCancel(handle)

    /** Blocks until the worker finishes; no callback runs after this. */
    override fun close() = CardigannNative.nativeRequestFree(handle)
}

/**
 * One engine handle.
 *
 * @param defsDir definitions cache directory (`null` → app default dir)
 * @param flaresolverrUrl optional FlareSolverr base URL, e.g. `http://127.0.0.1:8191`
 * @param timeoutSecs per-definition request budget (seconds)
 */
class Cardigann @JvmOverloads constructor(
    defsDir: String? = null,
    flaresolverrUrl: String? = null,
    timeoutSecs: Long = 15,
) : AutoCloseable {
    private var handle: Long = CardigannNative.nativeClientNew(defsDir, flaresolverrUrl, timeoutSecs)
    init {
        check(handle != 0L) { "cardigann: " + CardigannNative.nativeLastError() }
    }

    /** Extra link for a definition id, tried before its own links
     * (e.g. magnetissimo → a local bitmagnet torznab). */
    fun addLink(defId: String, url: String) {
        if (CardigannNative.nativeAddLink(handle, defId, url) != 0) {
            error("cardigann: " + CardigannNative.nativeLastError())
        }
    }

    /** Remove a previously added extra link; applies to the live client, idempotent. */
    fun removeLink(defId: String, url: String) {
        if (CardigannNative.nativeRemoveLink(handle, defId, url) != 0) {
            error("cardigann: " + CardigannNative.nativeLastError())
        }
    }

    /** Per-definition `settings:` override; `value = null` removes it, `""` masks the default. */
    fun setConfig(defId: String, key: String, value: String?) {
        if (CardigannNative.nativeSetConfig(handle, defId, key, value) != 0) {
            error("cardigann: " + CardigannNative.nativeLastError())
        }
    }

    /** Exclude/include a definition in multi-definition searches (single-id search still runs it). */
    fun setDisabled(defId: String, disabled: Boolean) {
        if (CardigannNative.nativeSetDisabled(handle, defId, disabled) != 0) {
            error("cardigann: " + CardigannNative.nativeLastError())
        }
    }

    /** JSON catalogue of public definitions with their editable settings. */
    fun definitions(): String = CardigannNative.nativeDefinitions(handle)

    /** Fetch/refresh definitions; returns definitions on disk or -1. */
    fun sync(force: Boolean = false): Int = CardigannNative.nativeSync(handle, force)

    /** Coverage report JSON: `{total, public, private, runnable, defs, errors}`. */
    fun audit(): String = CardigannNative.nativeAudit(handle)

    /** JSON array of runnable definition ids. */
    fun runnableIds(): String = CardigannNative.nativeRunnableIds(handle)

    /** Search one definition; JSON array of rows. */
    fun search(defId: String, query: String, cat: String = "All"): String =
        CardigannNative.nativeSearch(handle, defId, query, cat)

    /** Search every runnable definition; JSON array of rows. */
    fun searchAll(query: String, cat: String = "All"): String =
        CardigannNative.nativeSearchAll(handle, query, cat)

    /**
     * Streaming search: returns immediately, [callback] gets one call per
     * definition as it finishes plus a final `done = true`. `defId = null`
     * streams every runnable definition.
     *
     * ```kotlin
     * val req = cx.searchStream(query = "ubuntu") { id, rows, err, done -> ... }
     * req.use { /* ... */ }   // close() joins the worker
     * ```
     */
    @JvmOverloads
    fun searchStream(
        defId: String? = null,
        query: String,
        cat: String? = "All",
        callback: CardigannCallback,
    ): CardigannRequest {
        val req = CardigannNative.nativeSearchStream(handle, defId, query, cat, callback)
        check(req != 0L) { "cardigann: " + CardigannNative.nativeLastError() }
        return CardigannRequest(req)
    }

    /** Last error on the calling thread ("" when none). */
    fun lastError(): String = CardigannNative.nativeLastError()

    override fun close() {
        if (handle != 0L) {
            CardigannNative.nativeClientFree(handle)
            handle = 0L
        }
    }

    companion object {
        @JvmStatic
        fun version(): String = CardigannNative.nativeVersion()
    }
}

/** JNI surface — mirrors `src/jni_bridge.rs`; keep names in step. */
internal object CardigannNative {
    init {
        System.loadLibrary("cardigann")
    }

    external fun nativeVersion(): String
    external fun nativeLastError(): String
    external fun nativeClientNew(defsDir: String?, flaresolverrUrl: String?, timeoutSecs: Long): Long
    external fun nativeClientFree(handle: Long)
    external fun nativeAddLink(handle: Long, defId: String, url: String): Int
    external fun nativeRemoveLink(handle: Long, defId: String, url: String): Int
    external fun nativeSetConfig(handle: Long, defId: String, key: String, value: String?): Int
    external fun nativeSetDisabled(handle: Long, defId: String, disabled: Boolean): Int
    external fun nativeDefinitions(handle: Long): String
    external fun nativeSync(handle: Long, force: Boolean): Int
    external fun nativeSearch(handle: Long, defId: String?, query: String, cat: String?): String
    external fun nativeSearchAll(handle: Long, query: String, cat: String?): String
    external fun nativeAudit(handle: Long): String
    external fun nativeRunnableIds(handle: Long): String
    external fun nativeSearchStream(
        handle: Long, defId: String?, query: String, cat: String?, callback: CardigannCallback
    ): Long
    external fun nativeRequestCancel(req: Long)
    external fun nativeRequestFree(req: Long)
}
