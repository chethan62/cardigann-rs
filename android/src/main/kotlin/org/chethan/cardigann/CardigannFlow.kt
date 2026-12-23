package org.chethan.cardigann

import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/** One streamed batch from [Cardigann.searchStreamFlow]. */
sealed interface CardigannEvent {
    /** Rows (JSON array) for one definition. */
    data class Rows(val defId: String, val rowsJson: String) : CardigannEvent

    /** One definition failed; the stream continues with the rest. */
    data class Failed(val defId: String, val error: String) : CardigannEvent

    /** Final event: every definition has reported. */
    data object Done : CardigannEvent
}

/**
 * Streaming search as a cold [Flow] — one [CardigannEvent.Rows]/[Failed] per
 * definition as it finishes, then [CardigannEvent.Done]. Collecting cancels
 * the stream; leaving the collection (`cancel()` / `take`) cancels and joins
 * the worker thread.
 *
 * Needs `kotlinx-coroutines-core` on the classpath.
 *
 * ```kotlin
 * cx.searchStreamFlow(query = "ubuntu").collect { ev ->
 *     when (ev) {
 *         is CardigannEvent.Rows -> rows += ev.rowsJson
 *         is CardigannEvent.Failed -> log("${ev.defId}: ${ev.error}")
 *         CardigannEvent.Done -> log("finished")
 *     }
 * }
 * ```
 */
fun Cardigann.searchStreamFlow(
    defId: String? = null,
    query: String,
    cat: String? = "All",
): Flow<CardigannEvent> = callbackFlow {
    val req = searchStream(defId = defId, query = query, cat = cat) { id, rowsJson, error, done ->
        val ev = when {
            done -> CardigannEvent.Done
            rowsJson != null -> CardigannEvent.Rows(id ?: "", rowsJson)
            else -> CardigannEvent.Failed(id ?: "", error ?: "unknown error")
        }
        trySend(ev)
        if (done) close()
    }
    awaitClose {
        req.cancel()
        req.close()
    }
}
