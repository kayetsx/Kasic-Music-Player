package app.kasic.android

import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/** One lyric line; [ms] is when it starts, or -1 when the lyrics have no timing. */
data class LyricLine(val ms: Long, val text: String)

/** [credit]: what to show under the lyrics, with links. */
data class SongLyrics(val lines: List<LyricLine>, val credit: List<Pair<String, String>>) {
    val synced get() = lines.firstOrNull()?.ms?.let { it >= 0 } == true
}

/**
 * Lyrics from open sources any app may ask, best first:
 * Unison (community, by video id, then by name), LRCLIB (by bare title, length within 3 s), then YouTube Music's own Lyrics tab.
 */
object Lyrics {
    internal val http = OkHttpClient.Builder().callTimeout(10, TimeUnit.SECONDS).build()
    private const val AGENT = "Kasic/0.1"

    fun fetch(videoId: String, title: String, artist: String, durationMs: Long): SongLyrics? {
        val tries = listOf(
            { unison(videoId, title, artist, durationMs) },
            { lrclib(bareTitle(title), mainArtist(artist), durationMs) },
            { youtube(videoId) },
        )
        var plain: SongLyrics? = null
        for (t in tries) {
            val l = runCatching { t() }.getOrNull()?.let { it.copy(lines = it.lines.map { line -> line.copy(text = realKanji(line.text)) }) } ?: continue
            if (l.synced) return l
            if (plain == null) plain = l // keep looking for timed lyrics, but remember the words
        }
        return plain
    }

    /** Some lyrics are typed with radicals that only look like the kanji (U+2F47 for 日), which translators misread. */
    internal fun realKanji(text: String) = text.replace(Regex("[\u2F00-\u2FD5]")) { java.text.Normalizer.normalize(it.value, java.text.Normalizer.Form.NFKC) }

    // --- Unison (unison.betterlyrics.org): asks every app to credit it ---

    private fun unison(videoId: String, title: String, artist: String, durationMs: Long): SongLyrics? {
        fun ask(vararg query: Pair<String, String>): JSONObject? {
            val url = "https://unison.betterlyrics.org/lyrics".toHttpUrl().newBuilder().apply { query.forEach { (k, v) -> addQueryParameter(k, v) } }.build()
            return get(url.toString())?.let { JSONObject(it).optJSONObject("data") }?.takeIf { it.optString("lyrics").isNotBlank() }
        }
        // with an id it ignores the names, so a song known under another video needs a second look
        val (song, by) = bareTitle(title) to mainArtist(artist)
        val data = ask("v" to videoId)
            ?: (if (song.isBlank() || by.isBlank() || durationMs <= 0) null else ask("song" to song, "artist" to by, "duration" to (durationMs / 1000).toString())) ?: return null
        val text = data.optString("lyrics")
        val lines = when (data.optString("format")) {
            "ttml" -> parseTtml(text)
            "lrc" -> parseLrc(text)
            else -> text.lines().map { LyricLine(-1, it) }
        }
        return lines.takeIf { it.isNotEmpty() }?.let { SongLyrics(it, unisonCredit(data, videoId)) }
    }

    /** Unison asks apps to name and link both the song's page and whoever submitted it. */
    internal fun unisonCredit(data: JSONObject, videoId: String) = listOfNotNull(
        "Lyrics from Unison" to "https://unison.betterlyrics.org/song/${data.optString("videoId").ifEmpty { videoId }}",
        data.optJSONObject("submitter")?.let { s ->
            val name = s.optString("displayName"); val key = s.optString("keyId")
            if (name.isEmpty() || key.isEmpty()) null else "submitted by $name" to "https://unison.betterlyrics.org/curator/$key"
        },
    )

    // --- LRCLIB (lrclib.net) ---

    private fun lrclib(title: String, artist: String, durationMs: Long): SongLyrics? {
        if (title.isBlank()) return null
        val url = "https://lrclib.net/api/search".toHttpUrl().newBuilder()
            .addQueryParameter("track_name", title)
            .apply { if (artist.isNotBlank()) addQueryParameter("artist_name", artist) }.build()
        val hits = get(url.toString())?.let(::JSONArray) ?: return null
        return pick((0 until hits.length()).map { hits.getJSONObject(it) }, durationMs)?.let { SongLyrics(it, listOf("Lyrics from LRCLIB" to "https://lrclib.net")) }
    }

    /** The lines of the hit that fits a song this long. */
    internal fun pick(all: List<JSONObject>, durationMs: Long): List<LyricLine>? {
        val hasSynced = { o: JSONObject -> o.optString("syncedLyrics").let { it.isNotBlank() && it != "null" } }
        // names alone can match a cover or a remix, so prefer a hit as long as this song
        val close = all.filter { durationMs <= 0 || abs(it.optDouble("duration", 0.0) * 1000 - durationMs) <= 3000 }
        val best = agreed(close.filter(hasSynced)) ?: close.firstOrNull()
            // another length is another version: its words fit, its timing doesn't
            ?: return all.firstOrNull(hasSynced)?.let { hit -> parseLrc(hit.optString("syncedLyrics")).map { it.copy(ms = -1) }.ifEmpty { null } }
        val lines = if (hasSynced(best)) parseLrc(best.optString("syncedLyrics"))
        else best.optString("plainLyrics").takeIf { it.isNotBlank() && it != "null" }?.lines()?.map { LyricLine(-1, it) } ?: return null
        return lines.ifEmpty { null }
    }

    /** The timing most uploads share: some carry the album version's times under an acoustic one's name. */
    internal fun agreed(hits: List<JSONObject>): JSONObject? {
        val ends = hits.mapNotNull { hit ->
            val sung = parseLrc(hit.optString("syncedLyrics")).filter { it.text.isNotBlank() }
            if (sung.isEmpty()) null else Triple(hit, sung.first().ms, sung.last().ms)
        }
        return ends.maxByOrNull { a -> ends.count { abs(a.second - it.second) < 1000 && abs(a.third - it.third) < 1000 } }?.first
    }

    // --- YouTube Music's own Lyrics tab: words only ---

    private fun youtube(videoId: String): SongLyrics? =
        InnerTube.lyrics(videoId)?.let { text -> SongLyrics(text.lines().map { LyricLine(-1, it) }, listOf("Lyrics from YouTube Music" to "https://music.youtube.com/watch?v=$videoId")) }

    private fun get(url: String): String? {
        val req = okhttp3.Request.Builder().url(url).header("User-Agent", AGENT).build()
        return http.newCall(req).execute().use { if (it.isSuccessful) it.body?.string() else null }
    }

    // --- titles: what lyrics sites file a song under ---

    private val featuring = Regex("""\s*[(\[](feat|ft|with|prod)\.?\s[^)\]]*[)\]]""", RegexOption.IGNORE_CASE)
    private val edition = Regex("""\s*[-–(\[]\s*[^-–()\[\]]*(remaster|version|edit|mix|live|mono|stereo|deluxe|from )[^)\]]*[)\]]?\s*$""", RegexOption.IGNORE_CASE)

    fun bareTitle(title: String) = title.replace(featuring, "").replace(edition, "").trim()

    fun mainArtist(artist: String) = artist.split(Regex("""\s*(,|&| x | feat\.? | ft\.? | dan )\s*""", RegexOption.IGNORE_CASE)).first().trim()

    // --- formats ---

    private val stamp = Regex("""^\[(\d+):(\d+(?:\.\d+)?)]\s?(.*)$""")

    fun parseLrc(text: String): List<LyricLine> = text.lines().mapNotNull { line ->
        stamp.find(line.trim())?.destructured?.let { (m, s, words) -> LyricLine(m.toLong() * 60_000 + (s.toDouble() * 1000).toLong(), words) }
    }

    private val ttmlLine = Regex("""<p\b[^>]*\bbegin="([^"]+)"[^>]*>(.*?)</p>""", RegexOption.DOT_MATCHES_ALL)
    private val tag = Regex("<[^>]+>")
    private val charCode = Regex("&#(\\d{1,7}|[xX][0-9a-fA-F]{1,6});")

    fun parseTtml(text: String): List<LyricLine> = ttmlLine.findAll(text).map { m ->
        val words = m.groupValues[2].replace(tag, "").replace(charCode) { c -> c.groupValues[1].let { if (it[0] in "xX") it.drop(1).toInt(16) else it.toInt() }.takeIf(Character::isValidCodePoint)?.let { String(Character.toChars(it)) }.orEmpty() }
            .replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
            .replace(Regex("\\s+"), " ").trim()
        LyricLine(ttmlTime(m.groupValues[1]), words)
    }.toList()

    /** TTML clock times: "12.3s", "1:02.5", "00:01:02.500". */
    fun ttmlTime(t: String): Long {
        if (t.endsWith("s")) return (t.dropLast(1).toDouble() * 1000).toLong()
        return (t.split(":").map { it.toDouble() }.fold(0.0) { acc, p -> acc * 60 + p } * 1000).toLong()
    }
}
