package app.kasic.android

import androidx.javascriptengine.JavaScriptIsolate
import androidx.javascriptengine.JavaScriptSandbox
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * Solves the challenges on signed-in stream links (the `sig` signature and the `n` throttling
 * parameter) with yt-dlp's EJS solver (assets/ejs, Unlicense), run in Android's
 * JavaScript sandbox (WebView's V8): QuickJS took over two minutes per player on a phone.
 * NewPipe's own deobfuscator no longer finds its function in YouTube's player.
 */
object Solver {
    // one job at a time, so a song and the next one's prefetch don't prepare the player twice
    private val thread = Executors.newSingleThreadExecutor { Thread(it, "solver") }
    private val http = OkHttpClient()
    private var sandbox: JavaScriptSandbox? = null
    private var ctx: JavaScriptIsolate? = null
    private var playerId: String? = null
    private var checkedAt = 0L
    @Volatile var sts = 0; private set
    lateinit var app: android.content.Context

    /** Start getting the player ready in the background, so the first song doesn't wait for it. */
    fun warm() { thread.execute { runCatching { prepare() }.onFailure { android.util.Log.w("Kasic", "solver warm-up failed: $it") } } }

    /** Get the current player ready; blocks. Returns the player's signature timestamp. */
    fun ready(): Int = thread.submit<Int> { runCatching { prepare() }.getOrElse { drop(); prepare() }; sts }.get()

    fun solve(n: String?, sig: String?): Pair<String?, String?> = thread.submit<Pair<String?, String?>> {
        fun run(kind: String, input: String?) = input?.let { ctx!!.evaluateJavaScriptAsync("_r.$kind(${JSONObject.quote(it)})").get() }
        fun both(): Pair<String?, String?> { prepare(); return run("n", n) to run("sig", sig) }
        // Android may have killed the sandbox's process: start a new one and try once more
        runCatching { both() }.getOrElse { android.util.Log.w("Kasic", "solver restarts", it); drop(); both() }
    }.get()

    private fun drop() {
        runCatching { ctx?.close() }; runCatching { sandbox?.close() }
        ctx = null; sandbox = null
    }

    private fun get(url: String) = http.newCall(Request.Builder().url(url).header("User-Agent", YtMusic.USER_AGENT).build()).execute().use {
        check(it.isSuccessful) { "HTTP ${it.code} for $url" }
        it.body!!.string()
    }

    private fun prepare() {
        // YouTube rolls out a new player every few days: look again hourly
        if (ctx != null && System.currentTimeMillis() - checkedAt < 3600_000L) return
        val id = Regex("""player\\?/([0-9a-f]{8})\\?/""").find(get("https://www.youtube.com/iframe_api"))?.groupValues?.get(1)
            ?: error("No player version in iframe_api")
        checkedAt = System.currentTimeMillis()
        if (id == playerId && ctx != null) return
        val base = get("https://www.youtube.com/s/player/$id/player_ias.vflset/en_US/base.js")
        val newSts = Regex("""(?:signatureTimestamp|sts):(\d{5})""").find(base)?.groupValues?.get(1)?.toInt() ?: error("No signatureTimestamp in player $id")
        fun asset(name: String) = app.assets.open("ejs/$name").bufferedReader().use { it.readText() }
        val box = sandbox ?: JavaScriptSandbox.createConnectedInstanceAsync(app).get().also { sandbox = it }
        check(box.isFeatureSupported(JavaScriptSandbox.JS_FEATURE_EVALUATE_WITHOUT_TRANSACTION_LIMIT)) { "This phone's WebView is too old for the solver" }
        runCatching { ctx?.close() }
        ctx = null // until the new one is ready, so a failure here is tried again
        val c = box.createIsolate()
        val t = System.currentTimeMillis()
        val input = JSONObject().put("type", "player").put("player", base).put("output_preprocessed", true).put("requests", org.json.JSONArray())
        c.evaluateJavaScriptAsync(asset("yt.solver.lib.min.js") + "\nObject.assign(globalThis, lib);\n" + asset("yt.solver.core.min.js") + "\n'ok'").get()
        // prepare the player and keep its solver functions in _r, without sending the 4 MB script back to Kotlin
        val ok = c.evaluateJavaScriptAsync("""(function(){ var out = jsc($input); if (!out.preprocessed_player) return JSON.stringify(out).slice(0, 300);
            globalThis._r = {n: null, sig: null}; (new Function('_result', out.preprocessed_player))(_r); return 'ok'; })()""").get()
        check(ok == "ok") { "Solver failed on player $id: $ok" }
        ctx = c; playerId = id; sts = newSts
        android.util.Log.i("Kasic", "solver ready for player $id in ${System.currentTimeMillis() - t} ms")
    }
}
