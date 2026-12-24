package org.chethan.cardigann.sample

import android.app.Activity
import android.os.Bundle
import android.util.Log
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
    private var engine: Cardigann? = null
    private var engineFs: String? = null
    private lateinit var status: TextView
    private lateinit var results: TextView
    private lateinit var query: EditText
    private lateinit var defId: EditText
    private lateinit var fsUrl: EditText
    private lateinit var extraLink: EditText
    private var streamJob: Job? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val prefs by lazy { getSharedPreferences("cardigann", MODE_PRIVATE) }

    companion object {
        private const val TAG = "CardigannSample"
        private const val KEY_QUERY = "query"
        private const val KEY_DEF_ID = "def_id"
        private const val KEY_FS = "flaresolverr_url"
        private const val KEY_EXTRA = "extra_link"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = (16 * resources.displayMetrics.density).toInt()
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        val defaultQuery = "ubuntu"
        query = EditText(this).apply {
            hint = "query"
            // Cleared/never-saved query falls back to the default (empty can't search).
            setText(prefs.getString(KEY_QUERY, "")?.ifEmpty { defaultQuery } ?: defaultQuery)
            // Leaving the field empty restores the default right away.
            setOnFocusChangeListener { _, hasFocus ->
                if (!hasFocus && text.isBlank()) setText(defaultQuery)
            }
        }
        defId = EditText(this).apply {
            hint = "definition id (blank = every runnable definition)"
            setText(prefs.getString(KEY_DEF_ID, ""))
        }
        fsUrl = EditText(this).apply {
            hint = "FlareSolverr URL (optional), e.g. http://127.0.0.1:8191"
            setSingleLine(true)
            setText(prefs.getString(KEY_FS, ""))
        }
        val button = Button(this).apply { text = "Stream search" }
        status = TextView(this).apply { text = "starting…" }
        results = TextView(this).apply { setTextIsSelectable(true) }
        extraLink = EditText(this).apply {
            hint = "Extra link defId=url (optional), e.g. magnetissimo=http://127.0.0.1:3333/torznab"
            setSingleLine(true)
            setText(prefs.getString(KEY_EXTRA, ""))
        }
        listOf(query, defId, fsUrl, extraLink, button, status, results).forEach { layout.addView(it) }
        setContentView(ScrollView(this).apply { addView(layout) })

        try {
            // Writable app cache dir the engine syncs definitions into.
            val cx = engineFor("")
            status.text = "cardigann ${Cardigann.version()} ready — syncing definitions…"
            scope.launch(Dispatchers.IO) {
                val n = runCatching { cx.sync(false) }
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

    /** Engine for the current FlareSolverr URL (rebuilt when the field changes). */
    private fun engineFor(fs: String): Cardigann {
        if (engine == null || engineFs != fs) {
            engine?.close()
            engine = Cardigann(
                defsDir = filesDir.absolutePath + "/cardigann/definitions",
                flaresolverrUrl = fs.ifEmpty { null },
                // 20 s: a cold FlareSolverr challenge solve can take ~13 s.
                timeoutSecs = 20,
            )
            engineFs = fs
        }
        return engine!!
    }

    private fun stream(q: String, id: String?) {
        val text = if (q.isEmpty()) {
            query.setText("ubuntu")
            "ubuntu"
        } else q
        val cx = try {
            engineFor(fsUrl.text.toString().trim())
        } catch (t: Throwable) {
            status.text = "engine: ${t.message}"
            return
        }
        streamJob?.cancel() // cancels + joins the previous worker via awaitClose
        extraLink.text.toString().trim().takeIf { it.contains('=') }?.let { spec ->
            val d = spec.substringBefore('=').trim()
            val u = spec.substringAfter('=').trim()
            try {
                cx.addLink(d, u)
            } catch (t: Throwable) {
                results.text = "addLink failed: ${t.message}\n"
            }
        }
        results.text = "streaming ${id ?: "all definitions"} for \"$text\"…\n\n"
        status.text = "streaming…"
        var defs = 0
        var rows = 0
        streamJob = scope.launch {
            cx.searchStreamFlow(defId = id, query = text).collect { ev ->
                when (ev) {
                    is CardigannEvent.Rows -> {
                        defs++
                        rows++
                        Log.d(TAG, "rows ${ev.defId}: ${ev.rowsJson.take(300)}")
                        results.append("${ev.defId}: ${ev.rowsJson.take(240)}\n\n")
                    }
                    is CardigannEvent.Failed -> {
                        defs++
                        Log.d(TAG, "failed ${ev.defId}: ${ev.error}")
                        results.append("${ev.defId}: error ${ev.error}\n")
                    }
                    CardigannEvent.Done -> {
                        Log.d(TAG, "done defs=$defs rows=$rows")
                        status.text = "done — $defs definitions, $rows with rows"
                    }
                }
            }
        }
    }

    override fun onPause() {
        super.onPause()
        prefs.edit()
            .putString(KEY_QUERY, query.text.toString().trim())
            .putString(KEY_DEF_ID, defId.text.toString().trim())
            .putString(KEY_FS, fsUrl.text.toString().trim())
            .putString(KEY_EXTRA, extraLink.text.toString().trim())
            .apply()
    }

    override fun onDestroy() {
        super.onDestroy()
        streamJob?.cancel()
        engine?.close()
    }
}
