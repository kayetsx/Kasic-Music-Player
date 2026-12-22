package app.kasic.android

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import org.json.JSONObject
import okhttp3.RequestBody.Companion.toRequestBody
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.ServiceList
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request
import org.schabi.newpipe.extractor.downloader.Response
import org.schabi.newpipe.extractor.search.SearchInfo
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeSearchQueryHandlerFactory
import org.schabi.newpipe.extractor.stream.DeliveryMethod
import org.schabi.newpipe.extractor.stream.StreamInfo
import org.schabi.newpipe.extractor.stream.StreamInfoItem

data class Song(val title: String, val artist: String, val url: String, val thumb: String?, val seconds: Long)

/** YouTube Music search and stream lookup through NewPipeExtractor. Call off the main thread. */
object YtMusic {
    const val USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0"
    private val http = OkHttpClient()

    init {
        NewPipe.init(object : Downloader() {
            override fun execute(request: Request): Response {
                val body = request.dataToSend()?.toRequestBody()
                val builder = okhttp3.Request.Builder()
                    .url(request.url())
                    .method(request.httpMethod(), body)
                    .header("User-Agent", USER_AGENT)
                request.headers().forEach { (name, values) ->
                    builder.removeHeader(name)
                    values.forEach { builder.addHeader(name, it) }
                }
                http.newCall(builder.build()).execute().use { r ->
                    return Response(r.code, r.message, r.headers.toMultimap(), r.body?.string(), r.request.url.toString())
                }
            }
        })
    }


    private val streams = java.util.concurrent.ConcurrentHashMap<String, String>()
    /** Which source each song is on: 0 = visionOS, 1 = signed-in TV client with the EJS solver, 2 = NewPipe. A failure or 403 moves a song to the next one. */
    private val sourceOf = java.util.concurrent.ConcurrentHashMap<String, Int>()
    const val SOURCES = 3

    /** Direct audio stream URL for a YouTube watch URL. Blocks; cached because every seek asks again. */
    fun streamUrl(pageUrl: String): String {
        // links carry their own end time (expire=, in seconds): fetch a new one shortly before it
        streams[pageUrl]?.let { url ->
            val expire = android.net.Uri.parse(url).getQueryParameter("expire")?.toLongOrNull()
            if (expire == null || expire * 1000 > System.currentTimeMillis() + 60_000) return url
        }
        return resolve(pageUrl).also { streams[pageUrl] = it }
    }

    private fun resolve(pageUrl: String): String {
        val sources = listOf(::visionStream, ::tvStream, ::newPipeStream)
        var i = sourceOf[pageUrl] ?: 0
        while (true) {
            val result = runCatching { sources[i](pageUrl) }
            if (result.isSuccess) { sourceOf[pageUrl] = i; return result.getOrThrow() }
            // none worked (no connection, say): start from the first one next time
            if (i == sources.lastIndex) { sourceOf.remove(pageUrl); result.getOrThrow() }
            android.util.Log.w("Kasic", "source $i failed: ${result.exceptionOrNull()?.message}", result.exceptionOrNull()?.takeIf { it.message == null })
            i++
        }
    }

    fun source(pageUrl: String) = sourceOf[pageUrl] ?: 0

    /** After a 403: forget the URL and use the next source. False when none is left. */
    fun nextSource(pageUrl: String): Boolean {
        streams.remove(pageUrl)
        val next = (sourceOf[pageUrl] ?: 0) + 1
        if (next >= SOURCES) { sourceOf.remove(pageUrl); return false }
        sourceOf[pageUrl] = next
        return true
    }

    private fun newPipeStream(pageUrl: String): String {
        val audio = StreamInfo.getInfo(ServiceList.YouTube, pageUrl).audioStreams
            .filter { it.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP && it.isUrl }
        return (audio.maxByOrNull { it.averageBitrate } ?: error("No playable audio")).content
    }

    // The TV client yt-dlp uses by default (yt_dlp/extractor/youtube/_base.py, 'tv_samsung').
    const val TV_USER_AGENT = "Mozilla/5.0 (SMART-TV; Linux; Tizen 2.4.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/2.4.0 TV Safari/538.1"
    private const val TV_VERSION = "5.20260707"

    // How playback works (mirrors yt-dlp's 'visionos'): the visionOS client with a fresh
    // anonymous visitor ID gives plain stream URLs that need no signature, no PO token and no sign-in.
    const val VISION_USER_AGENT = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
    /** Links from our own visionOS request and the TV client: fetched with a plain GET. NewPipe's own visionOS links still need its POST. */
    val plainGet: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()
    /** Until when visionOS is skipped after YouTube's bot check, so songs don't wait on a refusal. */
    @Volatile private var botCheckUntil = 0L
    /** YouTube turns every song away now, not just one. */
    val botChecked get() = System.currentTimeMillis() < botCheckUntil

    // YouTube bot-checks brand-new visitor IDs on this network, while one already in use still plays, so
    // the ID is kept across restarts, and a new one replaces it only once a new one has played
    private val visitorPrefs get() = Solver.app.getSharedPreferences("visitor", android.content.Context.MODE_PRIVATE)

    /** A new anonymous visitor ID, read from music.youtube.com's page. */
    private fun newVisitor(): String {
        val req = okhttp3.Request.Builder().url("https://music.youtube.com/").header("User-Agent", USER_AGENT).header("Accept-Language", "en").build()
        val html = http.newCall(req).execute().use { it.body?.string() ?: "" }
        return Regex("\"VISITOR_DATA\":\"([^\"]+)\"").find(html)?.groupValues?.get(1) ?: error("No visitor ID from YouTube Music")
    }

    private fun visionStream(pageUrl: String): String {
        if (botChecked) error("visionOS bot-checked lately")
        val kept = visitorPrefs.getString("id", null)
        return runCatching { visionPlayer(pageUrl, kept ?: error("no visitor ID yet")) }.recoverCatching {
            if (it.message?.contains("your age") == true) throw it
            // try once with a new ID, and keep it only if it plays
            val v = newVisitor()
            visionPlayer(pageUrl, v).also { visitorPrefs.edit().putString("id", v).apply() }
        }.onFailure {
            if (it.message?.contains("not a bot") == true) botCheckUntil = System.currentTimeMillis() + 10 * 60_000L
        }.getOrThrow()
    }

    private fun visionPlayer(pageUrl: String, visitorData: String): String {
        val id = android.net.Uri.parse(pageUrl).getQueryParameter("v") ?: error("No video id")
        val body = JSONObject()
            .put("context", JSONObject().put("client", JSONObject()
                .put("clientName", "VISIONOS").put("clientVersion", "1.02")
                .put("deviceMake", "Apple").put("deviceModel", "RealityDevice17,1")
                .put("userAgent", VISION_USER_AGENT).put("osName", "visionOS").put("osVersion", "26.5.23O471")
                .put("hl", "en").put("gl", "US").put("visitorData", visitorData)))
            .put("videoId", id).put("contentCheckOk", true).put("racyCheckOk", true)
        val req = okhttp3.Request.Builder()
            .url("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .post(body.toString().toRequestBody("application/json".toMediaType()))
            .header("User-Agent", VISION_USER_AGENT)
            .header("X-YouTube-Client-Name", "101").header("X-YouTube-Client-Version", "1.02")
            .header("X-Goog-Visitor-Id", visitorData).header("Origin", "https://www.youtube.com")
            .build()
        val text = http.newCall(req).execute().use { it.body!!.string() }
        val json = JSONObject(text)
        val formats = json.optJSONObject("streamingData")?.optJSONArray("adaptiveFormats")
            ?: run {
                android.util.Log.w("Kasic", "visionOS: ${json.optJSONObject("playabilityStatus")?.toString()?.take(600) ?: text.take(300)}")
                error(json.optJSONObject("playabilityStatus")?.optString("reason")?.ifEmpty { null } ?: json.optJSONObject("error")?.optString("message") ?: "No streams")
            }
        val all = (0 until formats.length()).map { formats.getJSONObject(it) }.filter { it.has("url") }
        // Opus (251) first, then AAC (140, 139)
        // shortcut: no HLS fallback for networks where YouTube cuts these files at 1 MiB; add it if songs stop after a few seconds
        return (listOf(251, 140, 139).firstNotNullOfOrNull { itag -> all.firstOrNull { it.optInt("itag") == itag }?.getString("url") } ?: error("No audio")).also { plainGet += it }
    }

    private fun tvStream(pageUrl: String): String {
        val id = android.net.Uri.parse(pageUrl).getQueryParameter("v") ?: error("No video id")
        val body = JSONObject()
            .put("context", JSONObject().put("client", JSONObject()
                .put("clientName", "TVHTML5").put("clientVersion", TV_VERSION)
                .put("deviceMake", "Samsung").put("deviceModel", "UKS9800")
                .put("userAgent", TV_USER_AGENT).put("osName", "Tizen").put("osVersion", "2.4.0")
                .put("hl", "en").put("gl", "US")))
            .put("videoId", id)
            .put("playbackContext", JSONObject().put("contentPlaybackContext", JSONObject()
                .put("signatureTimestamp", Solver.ready())
                .put("html5Preference", "HTML5_PREF_WANTS")))
            .put("contentCheckOk", true).put("racyCheckOk", true)
        val req = okhttp3.Request.Builder()
            .url("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .post(body.toString().toRequestBody("application/json".toMediaType()))
            .header("User-Agent", TV_USER_AGENT)
            .header("X-YouTube-Client-Name", "7").header("X-YouTube-Client-Version", TV_VERSION)
            .header("Origin", "https://www.youtube.com")
            .apply { Account.authHeaders("https://www.youtube.com").forEach { (k, v) -> header(k, v) } }
            .build()
        val json = http.newCall(req).execute().use { JSONObject(it.body!!.string()) }
        val formats = json.optJSONObject("streamingData")?.optJSONArray("adaptiveFormats")
            ?: error(json.optJSONObject("playabilityStatus")?.optString("reason") ?: "No streams")
        val best = (0 until formats.length()).map { formats.getJSONObject(it) }
            .filter { it.optString("mimeType").startsWith("audio/") }
            .maxByOrNull { it.optInt("bitrate") } ?: error("No audio")
        val url = best.optString("url").ifEmpty {
            val raw = best.optString("signatureCipher").ifEmpty { best.optString("cipher") }
            val cipher = raw.split('&').associate { it.substringBefore('=') to java.net.URLDecoder.decode(it.substringAfter('='), "UTF-8") }
            val s = cipher["s"] ?: error("No signature in stream (keys: ${best.keys().asSequence().toList()})")
            val sig = Solver.solve(null, s).second!!
            (cipher["url"] ?: error("No url in cipher")) + "&" + (cipher["sp"] ?: "signature") + "=" + java.net.URLEncoder.encode(sig, "UTF-8")
        }
        // the n parameter, unsolved, gets the download throttled to a crawl
        val uri = android.net.Uri.parse(url)
        val solved = uri.getQueryParameter("n")?.let { n ->
            val b = uri.buildUpon().clearQuery()
            for (k in uri.queryParameterNames) b.appendQueryParameter(k, if (k == "n") Solver.solve(n, null).first!! else uri.getQueryParameter(k))
            b.build().toString()
        } ?: url
        return solved.also { plainGet += it }
    }
}
