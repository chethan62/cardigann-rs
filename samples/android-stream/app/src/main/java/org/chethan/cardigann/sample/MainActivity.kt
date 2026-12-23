package org.chethan.cardigann.sample

import android.app.Activity
import android.os.Bundle
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.chethan.cardigann.Cardigann
import org.chethan.cardigann.CardigannEvent
import org.chethan.cardigann.searchStreamFlow

/**
 * Minimal sample: streams a search and appends rows per definition as the
 * worker thread reports them. No XML layout — built programmatically so the
 * app is just this file + the native library.
 */
class MainActivity : Activity() {
    private lateinit var engine: Cardigann
    private lateinit var status: TextView
    private lateinit var results: TextView
    private lateinit var query: EditText
    private lateinit var defId: EditText
    private var streamJob: Job? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = (16 * resources.displayMetrics.density).toInt()
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        query = EditText(this).apply { hint = "query"; setText("ubuntu") }
        defId = EditText(this).apply { hint = "definition id (blank = every runnable definition)" }
        val button = Button(this).apply { text = "Stream search" }
        status = TextView(this).apply { text = "starting…" }
        results = TextView(this).apply { setTextIsSelectable(true) }
        listOf(query, defId, button, status, results).forEach { layout.addView(it) }
        setContentView(ScrollView(this).apply { addView(layout) })

        try {
            // Writable app cache dir the engine syncs definitions into.
            engine = Cardigann(
                defsDir = filesDir.absolutePath + "/cardigann/definitions",
                timeoutSecs = 12,
            )
            status.text = "cardigann ${Cardigann.version()} ready — syncing definitions…"
            scope.launch(Dispatchers.IO) {
                val n = runCatching { engine.sync(false) }
                runOnUiThread {
                    status.text = n.fold(
                        { "cardigann ${Cardigann.version()} — $it definitions on disk" },
                        { "sync failed: ${it.message}" },
                    )
                }
            }
        } catch (t: Throwable) {
            status.text = "engine init failed: ${t.message}"
            return
        }
        button.setOnClickListener {
            stream(query.text.toString().trim(), defId.text.toString().trim().ifEmpty { null })
        }
    }

    private fun stream(q: String, id: String?) {
        if (q.isEmpty()) return
        streamJob?.cancel() // cancels + joins the previous worker via awaitClose
        results.text = "streaming ${id ?: "all definitions"} for \"$q\"…\n\n"
        status.text = "streaming…"
        var defs = 0
        var rows = 0
        streamJob = scope.launch {
            engine.searchStreamFlow(defId = id, query = q).collect { ev ->
                when (ev) {
                    is CardigannEvent.Rows -> {
                        defs++
                        rows++
                        results.append("${ev.defId}: ${ev.rowsJson.take(240)}\n\n")
                    }
                    is CardigannEvent.Failed -> {
                        defs++
                        results.append("${ev.defId}: error ${ev.error}\n")
                    }
                    CardigannEvent.Done -> status.text = "done — $defs definitions, $rows with rows"
                }
            }
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        streamJob?.cancel()
        engine.close()
    }
}
