package app.kasic.android

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.Locale

/** Which lines the listener wants under the lyrics, kept between launches. */
object ExtraLines {
    private val prefs = Solver.app.getSharedPreferences("settings", Context.MODE_PRIVATE)
    private var latin by mutableStateOf(prefs.getBoolean("romanize", false))
    private var meaning by mutableStateOf(prefs.getBoolean("translate", false))
    private var guitar by mutableStateOf(prefs.getBoolean("chords", false))
    var chords get() = guitar; set(on) { guitar = on; prefs.edit().putBoolean("chords", on).apply() }
    var romanize get() = latin; set(on) { latin = on; prefs.edit().putBoolean("romanize", on).apply() }
    var translate get() = meaning; set(on) { meaning = on; prefs.edit().putBoolean("translate", on).apply() }
}

/** Half tones the song is moved up or down, at the same speed: easier to sing, or to play with its chords. For one song. */
object Key {
    var by by mutableStateOf(0); private set
    fun move(to: Int) {
        by = to.coerceIn(-6, 6)
        Session.player?.playbackParameters = androidx.media3.common.PlaybackParameters(1f, Math.pow(2.0, by / 12.0).toFloat())
    }
}

/** Lyrics in Latin letters, and in the phone's language: a line for each line, empty where it adds nothing. As the desktop app does it. */
object Extras {
    // --- Latin letters: made on the phone, also offline ---

    /** lyric-romanizer is JavaScript, so it runs in a page nobody sees, closed again once it answered: it takes a lot of memory. */
    @SuppressLint("SetJavaScriptEnabled")
    suspend fun latin(lines: List<String>): List<String> {
        if (lines.none(::foreign)) return lines.map { "" }
        val answer = CompletableDeferred<String?>()
        return withContext(Dispatchers.Main) {
            val web = WebView(Solver.app)
            try {
                web.settings.javaScriptEnabled = true
                web.addJavascriptInterface(object { @JavascriptInterface fun postMessage(m: String) { answer.complete(m) } }, "ipc")
                web.webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) = serve(request.url.path.orEmpty(), lines)
                    // out of memory: without this Android would close Kasic too
                    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean { answer.complete(null); return true }
                }
                web.loadUrl("https://romanizer.invalid/")
                withTimeoutOrNull(60_000) { answer.await() }?.let { readLatin(it, lines.size) } ?: error("These lyrics couldn't be romanized")
            } finally { withContext(NonCancellable) { web.destroy() } }
        }
    }

    /** The page's own files and nothing else: it talks to nobody but Kasic. */
    private fun serve(path: String, lines: List<String>): WebResourceResponse {
        fun answer(type: String, body: java.io.InputStream) = WebResourceResponse(type, "utf-8", 200, "OK", mapOf("Content-Security-Policy" to "default-src 'self'"), body)
        return when {
            path == "/" -> answer("text/html", "<!doctype html><meta charset=utf-8><script src=/lines.js></script><script defer src=/page.js></script>".byteInputStream())
            path == "/lines.js" -> answer("text/javascript", "window.LINES = ${JSONArray(lines)}".byteInputStream())
            path == "/page.js" -> answer("text/javascript", Solver.app.assets.open("romanizer/page.js"))
            path.startsWith("/dict/") -> runCatching { answer("application/octet-stream", Solver.app.assets.open("romanizer/dict/${path.substringAfterLast('/')}".replace(".gz", ".bin"))) }.getOrElse { missing() }
            else -> missing()
        }
    }
    private fun missing() = WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), "".byteInputStream())

    /** Null when the answer doesn't have a line for each of ours. */
    internal fun readLatin(message: String, count: Int): List<String>? =
        JSONObject(message).optJSONArray("lines")?.takeIf { it.length() == count }?.let { a -> List(count) { a.getJSONObject(it).optString("text") } }

    /** Has a letter that isn't Latin. */
    internal fun foreign(text: String) = text.codePoints().anyMatch { Character.isLetter(it) && Character.UnicodeScript.of(it).let { s -> s != Character.UnicodeScript.LATIN && s != Character.UnicodeScript.COMMON && s != Character.UnicodeScript.INHERITED } }

    // --- translations: Unison's when it has them, else Google's ---

    /** Asked for once per song, then kept; Android clears them away when it needs the room. Blocks. */
    fun meaning(lines: List<String>, lang: String = language(Locale.getDefault())): List<String> {
        val key = MessageDigest.getInstance("SHA-256").digest((lang + "\n" + lines.joinToString("\n")).toByteArray()).joinToString("") { "%02x".format(it) }
        val kept = File(Solver.app.cacheDir, "lyrics/$key")
        runCatching { JSONArray(kept.readText()).let { a -> List(a.length()) { a.getString(it) } } }.getOrNull()?.takeIf { it.size == lines.size }?.let { return it }
        val (new, whole) = runCatching { unison(lines, lang) }.getOrNull()?.let { it to true } ?: google(lines, lang)
        if (whole && new.any { it.isNotEmpty() }) runCatching { kept.parentFile!!.mkdirs(); kept.writeText(JSONArray(new).toString()) }
        return new
    }

    private fun unison(lines: List<String>, lang: String): List<String>? {
        val body = JSONObject().put("lines", JSONArray(lines)).put("to", lang).toString().toRequestBody("application/json".toMediaType())
        val request = Request.Builder().url("https://unison.betterlyrics.org/translate").header("User-Agent", "Kasic/0.1").post(body).build()
        return Lyrics.http.newCall(request).execute().use { if (it.isSuccessful) meanings(JSONObject(it.body!!.string()), lines) else null }
    }

    /** Null when the answer doesn't have a line for each of ours. */
    internal fun meanings(reply: JSONObject, lines: List<String>): List<String>? = reply.optJSONArray("lines")?.takeIf { it.length() == lines.size }?.let { a ->
        lines.mapIndexed { i, line -> a.optJSONObject(i)?.takeIf { !it.isNull("translation") }?.optString("translation").orEmpty().new(line) }
    }

    /** Also tells whether every line got its answer. */
    private fun google(lines: List<String>, lang: String): Pair<List<String>, Boolean> {
        val out = MutableList(lines.size) { "" }
        var whole = true
        // it takes a few thousand letters at a time
        for (some in lines.indices.filter { lines[it].isNotBlank() }.chunked(40)) {
            val url = "https://translate.googleapis.com/translate_a/single".toHttpUrl().newBuilder().addQueryParameter("client", "gtx").addQueryParameter("sl", "auto").addQueryParameter("tl", lang).addQueryParameter("dt", "t").build()
            val request = Request.Builder().url(url).post(FormBody.Builder().add("q", some.joinToString("\n") { lines[it] }).build()).build()
            val reply = runCatching { Lyrics.http.newCall(request).execute().use { if (it.code == 429) null else { check(it.isSuccessful); JSONArray(it.body!!.string()) } } }
                .getOrElse { error("Couldn't reach Google Translate") } ?: error("Google Translate wants a break. Try again in a while")
            if (reply.optString(2) == lang) continue
            val cut = cut(reply, some.size)
            if (cut == null) whole = false else some.zip(cut).forEach { (i, new) -> out[i] = new.new(lines[i]) }
        }
        return out to whole
    }

    /** Google's answer cut back into lines; null when they don't add up, rather than words under the wrong line. */
    internal fun cut(reply: JSONArray, count: Int): List<String>? {
        val parts = reply.optJSONArray(0) ?: return null
        val all = (0 until parts.length()).joinToString("") { parts.optJSONArray(it)?.takeIf { p -> !p.isNull(0) }?.optString(0).orEmpty() }
        return all.split('\n').map { it.trim().replace(Regex("\\s+"), " ") }.takeIf { it.size == count }
    }

    /** Empty when it says the same as the line. */
    private fun String.new(line: String) = trim().let { if (it.equals(line.trim(), ignoreCase = true)) "" else it }

    /** A language as Google Translate names it. The tag, because Android's own `language` still says "in" for Indonesian. */
    internal fun language(l: Locale): String {
        val tag = l.toLanguageTag()
        if (l.language == "zh") return if (listOf("Hant", "TW", "HK", "MO").any { it in tag }) "zh-TW" else "zh-CN"
        return tag.substringBefore('-').takeIf { it.isNotEmpty() && it != "und" } ?: "en"
    }
}
