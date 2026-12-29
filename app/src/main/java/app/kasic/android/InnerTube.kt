package app.kasic.android

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/** Something on a YouTube Music page: a song (videoId) or a place to open (browseId: album, playlist, artist). */
data class Item(
    val title: String, val subtitle: String, val thumb: String?, val videoId: String?, val browseId: String?, val round: Boolean,
    val params: String? = null, val color: Long? = null, val icon: String? = null,
    /** as linked in the subtitle; null when nothing there links to an artist */
    val artist: String? = null,
) {
    val isSong get() = videoId != null && browseId == null
    // with no linked artist: subtitles read like "Song • Artist • Album • 3:12", so it's the first part that isn't a type word
    fun toSong() = Song(title, artist ?: subtitle.split(" • ").firstOrNull { it !in typeWords } ?: "", "https://www.youtube.com/watch?v=$videoId", thumb, 0)
    val target get() = browseId?.let { Target(it, params) }
}

private val typeWords = setOf("Song", "Video", "Album", "Single", "EP", "Playlist", "Artist", "Lagu", "Video musik")

/** A page to open: a browseId plus the params some pages (moods, genres) need. */
data class Target(val browseId: String, val params: String? = null)

enum class ShelfKind { CAROUSEL, LIST, GRID }
data class Shelf(val title: String, val items: List<Item>, val kind: ShelfKind, val more: Target? = null)
/** Where a page goes on: YouTube sends long ones a part at a time. [visitor] is who it sent the first part to; without it Home ends early. */
data class Next(val endpoint: String, val token: String, val visitor: String?)
data class Page(
    val title: String, val subtitle: String, val thumb: String?, val shelves: List<Shelf>, val artist: Boolean = false, val byline: String = "", val next: Next? = null,
    /** where the page was scrolled to, so tabs and Back return there, and it stays when more is added */
    val scroll: Lazy<androidx.compose.foundation.lazy.LazyListState> = lazy { androidx.compose.foundation.lazy.LazyListState() },
)
data class AccountInfo(val name: String, val photo: String?)

/** YouTube Music's own web API (the WEB_REMIX client music.youtube.com uses), signed in when [Account] is. */
object InnerTube {
    private const val ORIGIN = "https://music.youtube.com"
    private const val VERSION = "1.20260707.12.00" // yt-dlp's 'web_music'
    private val http = OkHttpClient()

    private fun post(endpoint: String, body: JSONObject, visitor: String? = null): JSONObject {
        val locale = Locale.getDefault()
        body.put("context", JSONObject().put("client", JSONObject()
            .put("clientName", "WEB_REMIX").put("clientVersion", VERSION)
            .put("hl", locale.language).put("gl", locale.country.ifEmpty { "US" }).putOpt("visitorData", visitor)))
        val req = okhttp3.Request.Builder()
            .url("$ORIGIN/youtubei/v1/$endpoint?prettyPrint=false")
            .post(body.toString().toRequestBody("application/json".toMediaType()))
            .header("User-Agent", YtMusic.USER_AGENT)
            .header("Origin", ORIGIN).header("Referer", "$ORIGIN/")
            .header("X-YouTube-Client-Name", "67").header("X-YouTube-Client-Version", VERSION)
            .apply { Account.authHeaders(ORIGIN).forEach { (k, v) -> header(k, v) } }
            .build()
        http.newCall(req).execute().use { r ->
            Account.absorb(r.headers("Set-Cookie"))
            val text = r.body?.string() ?: ""
            if (r.code == 401) Account.refused(req.header("Cookie"))
            if (!r.isSuccessful) error("YouTube Music answered ${r.code}")
            return JSONObject(text).also { if (toGuest(it)) Account.refused(req.header("Cookie")) }
        }
    }

    /** Whether YouTube took the request for a guest's. A sign-in it no longer accepts gets this, not an error. */
    internal fun toGuest(json: JSONObject): Boolean {
        val services = json.optJSONObject("responseContext")?.optJSONArray("serviceTrackingParams") ?: return false
        return (0 until services.length()).mapNotNull { services.optJSONObject(it)?.optJSONArray("params") }
            .flatMap { p -> (0 until p.length()).mapNotNull { p.optJSONObject(it) } }
            .any { it.optString("key") == "logged_in" && it.optString("value") == "0" }
    }

    fun browse(t: Target): Page {
        val json = post("browse", JSONObject().put("browseId", t.browseId).apply { t.params?.let { put("params", it) } })
        val page = parsePage(json)
        if (t.browseId.startsWith("FEmusic_")) return page.copy(next = feedNext(json))
        if (!t.browseId.startsWith("VL")) return page
        // a playlist sends ~100 songs at a time: fetch the rest, up to 1,000
        val more = mutableListOf<Item>()
        var token = firstMore(json)
        var n = 0
        while (token != null && n++ < 10) {
            val next = runCatching { post("browse", JSONObject().put("continuation", token)) }.getOrNull() ?: break
            mutableListOf<Pair<String, JSONObject>>().also { collect(next, setOf("musicResponsiveListItemRenderer"), it) }
                .mapNotNullTo(more) { (k, v) -> parseItem(k, v)?.takeIf { it.isSong } }
            token = continuation(next)
        }
        if (more.isEmpty()) return page
        val i = page.shelves.indexOfFirst { it.kind == ShelfKind.LIST }
        if (i < 0) return page
        return page.copy(shelves = page.shelves.toMutableList().also { it[i] = it[i].copy(items = it[i].items + more) })
    }

    /** The token for a playlist's next songs. Only from its own shelf: another one on the page brings songs YouTube suggests adding. */
    internal fun firstMore(json: JSONObject): String? = continuation(findObj(json, "musicPlaylistShelfRenderer"))

    private fun next(endpoint: String, json: JSONObject, token: String?) =
        token?.let { Next(endpoint, it, json.optJSONObject("responseContext")?.optString("visitorData")?.ifEmpty { null }) }

    /** Home goes on with more shelves, the library's grid with more covers. */
    private fun feedNext(json: JSONObject): Next? =
        next("browse", json, continuation(findObj(json, "sectionListRenderer")?.optJSONArray("continuations")) ?: continuation(findObj(json, "gridRenderer")))

    /** [page] with its next part added. */
    fun more(page: Page): Page {
        val next = page.next ?: return page
        return adding(post(next.endpoint, JSONObject().put("continuation", next.token), next.visitor), page)
    }

    internal fun adding(json: JSONObject, page: Page): Page {
        val shelves = parsePage(json).shelves
        // a part of a list or grid is its items alone: they go on where the last shelf ended
        val loose = if (shelves.isEmpty()) items(json) else emptyList()
        val last = page.shelves.lastOrNull()
        // a part with nothing in it is the end, whatever it says
        val token = if (shelves.isEmpty() && loose.isEmpty()) null else continuation(json)
        return page.copy(
            shelves = if (loose.isEmpty() || last == null) page.shelves + shelves else page.shelves.dropLast(1) + last.copy(items = last.items + loose),
            next = token?.let { page.next?.copy(token = it) },
        )
    }

    private fun continuation(json: Any?): String? =
        (findObj(json, "continuationCommand")?.optString("token") ?: findObj(json, "nextContinuationData")?.optString("continuation"))?.ifEmpty { null }

    /** Whether the signed-in account has liked [videoId] (null when YouTube doesn't say). */
    fun likeStatus(videoId: String): Boolean? {
        val json = post("next", JSONObject().put("videoId", videoId).put("isAudioOnly", true))
        val status = findObj(json, "likeButtonRenderer")?.optString("likeStatus")?.ifEmpty { null } ?: return null
        return status == "LIKE"
    }

    /** Likes or unlikes a song on the signed-in account (it lands in Liked songs). */
    fun like(videoId: String, on: Boolean) {
        post(if (on) "like/like" else "like/removelike", JSONObject().put("target", JSONObject().put("videoId", videoId)))
    }

    /** Song radio: songs like [videoId], as YouTube Music's Up next builds it. */
    fun radio(videoId: String): List<Item> {
        val json = post("next", JSONObject().put("videoId", videoId).put("playlistId", "RDAMVM$videoId").put("isAudioOnly", true))
        return mutableListOf<Pair<String, JSONObject>>().also { collect(json, setOf("playlistPanelVideoRenderer"), it) }.mapNotNull { (_, o) ->
            val id = o.optString("videoId").ifEmpty { return@mapNotNull null }
            // some radio entries come without art: fall back to the video's own still
            val thumb = (o.optJSONObject("thumbnail")?.optJSONArray("thumbnails"))?.lastUrl()?.let(::bigArt) ?: "https://i.ytimg.com/vi/$id/mqdefault.jpg"
            Item(o.text("title"), o.text("shortBylineText").ifEmpty { o.text("longBylineText").substringBefore(" • ") }, thumb, id, null, false)
        }
    }

    /** Search filters, as YouTube Music's own chips send them (ytmusicapi's params). */
    val searchFilters = listOf(null, "EgWKAQIIAWoMEA4QChADEAQQCRAF", "EgWKAQIgAWoMEA4QChADEAQQCRAF", "EgWKAQIYAWoMEA4QChADEAQQCRAF", "EgWKAQIoAWoMEA4QChADEAQQCRAF")

    /** YouTube Music's own search: the top result (often the artist), then songs, artists, albums, playlists. */
    fun search(query: String, params: String? = null): Page {
        val json = post("search", JSONObject().put("query", query).apply { params?.let { put("params", it) } })
        // only a filtered search goes on
        return parseSearch(json).copy(next = if (params == null) null else next("search", json, continuation(findObj(json, "musicShelfRenderer"))))
    }

    internal fun parseSearch(json: JSONObject): Page {
        // Search answers with one result per section, each labelled "Song", "Artist", "Album"...: group them by that label
        val results = mutableListOf<Item>()
        (findObj(json, "sectionListRenderer")?.optJSONArray("contents"))?.let { list ->
            for (i in 0 until list.length()) {
                val section = list.getJSONObject(i).optJSONObject("itemSectionRenderer") ?: continue
                val found = mutableListOf<Pair<String, JSONObject>>().also { collect(section, setOf("musicResponsiveListItemRenderer"), it) }
                found.mapNotNullTo(results) { (k, v) -> parseItem(k, v) }
            }
        }
        // labels come in the account's language ("Lagu", "Artis"), so order by what the items are: artists, then songs and videos, then the rest
        val shelves = results.groupBy { it.subtitle.substringBefore(" \u2022 ") }.entries
            .sortedBy { (_, items) -> when { items.first().round -> 0; items.first().videoId != null -> 1; else -> 2 } }
            .map { (label, items) ->
                val playable = items.first().videoId != null
                Shelf(label, items.map { it.copy(subtitle = it.subtitle.substringAfter(" \u2022 ", it.subtitle)) }, if (playable) ShelfKind.LIST else ShelfKind.CAROUSEL)
            }
        val page = parsePage(json).let { it.copy(shelves = shelves + it.shelves) }
        val card = findObj(json, "musicCardShelfRenderer") ?: return page
        val title = card.optJSONObject("title") ?: return page
        val nav = findObj(title, "navigationEndpoint")
        val browseId = findObj(nav, "browseEndpoint")?.optString("browseId")?.ifEmpty { null }
        val videoId = findObj(nav, "watchEndpoint")?.optString("videoId")?.ifEmpty { null }
        if (browseId == null && videoId == null) return page
        // a song's subtitle starts with its type in the listener's language ("Vídeo • Queen • ..."): drop it, the artist comes next
        val sub = card.optJSONObject("subtitle")?.let(::runs) ?: ""
        val top = Item(
            runs(title), if (browseId == null) sub.substringAfter(" \u2022 ", sub) else sub,
            (find(card.optJSONObject("thumbnail"), "thumbnails") as? JSONArray)?.lastUrl()?.let(::bigArt),
            videoId, browseId, round = browseId?.startsWith("UC") == true, artist = artistOf(card.optJSONObject("subtitle")),
        )
        return page.copy(shelves = listOf(Shelf("Top result", listOf(top), ShelfKind.LIST)) + page.shelves)
    }

    /** What YouTube Music suggests while a search is being typed. */
    fun suggestions(query: String): List<String> {
        val out = mutableListOf<Pair<String, JSONObject>>()
        collect(post("music/get_search_suggestions", JSONObject().put("input", query)), setOf("searchSuggestionRenderer"), out)
        return out.mapNotNull { it.second.optJSONObject("suggestion")?.let(::runs) }.filter { it.isNotBlank() }.distinct().take(8)
    }

    /** YouTube Music's own lyrics for a song (plain text), from its Lyrics tab. */
    fun lyrics(videoId: String): String? {
        val next = post("next", JSONObject().put("videoId", videoId).put("isAudioOnly", true))
        // the Lyrics tab's browseId starts with MPLYt; walk all browseIds to find it
        val ids = mutableListOf<String>()
        fun walk(n: Any?) {
            when (n) {
                is JSONObject -> for (k in n.keys()) { val v = n.get(k); if (k == "browseId" && v is String) ids += v else walk(v) }
                is JSONArray -> for (i in 0 until n.length()) walk(n.get(i))
            }
        }
        walk(next)
        val id = ids.firstOrNull { it.startsWith("MPLYt") } ?: return null
        val page = post("browse", JSONObject().put("browseId", id))
        return findObj(page, "musicDescriptionShelfRenderer")?.text("description")?.takeIf { it.isNotBlank() }
    }

    fun account(): AccountInfo? {
        val h = findObj(post("account/account_menu", JSONObject()), "activeAccountHeaderRenderer") ?: return null
        return AccountInfo(h.text("accountName"), h.optJSONObject("accountPhoto")?.optJSONArray("thumbnails")?.lastUrl())
    }

    // --- parsing: YouTube Music nests renderers deeply and moves them around, so search for them by name ---

    private val shelfKeys = setOf("musicCarouselShelfRenderer", "musicShelfRenderer", "musicPlaylistShelfRenderer", "gridRenderer")
    private val itemKeys = setOf("musicResponsiveListItemRenderer", "musicTwoRowItemRenderer", "musicNavigationButtonRenderer")

    fun parsePage(json: JSONObject): Page {
        val header = findWhere(json) { it.startsWith("music") && it.endsWith("HeaderRenderer") && it != "musicCarouselShelfBasicHeaderRenderer" }
        val artist = findObj(json, "musicImmersiveHeaderRenderer") != null || findObj(json, "musicVisualHeaderRenderer") != null
        val shelves = mutableListOf<Pair<String, JSONObject>>().also { collect(json, shelfKeys, it) }.mapNotNull { (key, shelf) ->
            val items = items(shelf)
            if (items.isEmpty()) return@mapNotNull null
            val title = when (key) {
                "musicCarouselShelfRenderer" -> findObj(shelf.optJSONObject("header"), "title")?.let { runs(it) } ?: ""
                "gridRenderer" -> shelf.optJSONObject("header")?.optJSONObject("gridHeaderRenderer")?.text("title") ?: ""
                else -> shelf.text("title")
            }
            val kind = when (key) {
                "musicCarouselShelfRenderer" -> ShelfKind.CAROUSEL
                "gridRenderer" -> ShelfKind.GRID
                else -> ShelfKind.LIST
            }
            // the shelf's own "more" page, where YouTube has one (its title links there)
            val more = (findObj(shelf.optJSONObject("header"), "browseEndpoint"))?.let { b -> b.optString("browseId").ifEmpty { null }?.let { Target(it, b.optString("params").ifEmpty { null }) } }
            Shelf(title, items, kind, more)
        }
        return Page(
            header?.text("title") ?: "",
            header?.let { h -> listOf("subtitle", "straplineTextOne", "secondSubtitle").map { h.text(it) }.filter { it.isNotBlank() }.joinToString(" • ") } ?: "",
            header?.let { find(it, "thumbnails") as? JSONArray }?.lastUrl()?.let(::bigArt),
            shelves, artist, header?.text("straplineTextOne") ?: "",
        )
    }

    private fun items(json: JSONObject) = mutableListOf<Pair<String, JSONObject>>().also { collect(json, itemKeys, it) }.mapNotNull { (k, v) -> parseItem(k, v) }

    private fun parseItem(key: String, o: JSONObject): Item? {
        val nav = o.optJSONObject("navigationEndpoint")
        val browse = nav?.optJSONObject("browseEndpoint")
        val pageType = browse?.optJSONObject("browseEndpointContextSupportedConfigs")?.optJSONObject("browseEndpointContextMusicConfig")?.optString("pageType")
        val thumb = (find(o.optJSONObject("thumbnail") ?: o.optJSONObject("thumbnailRenderer"), "thumbnails") as? JSONArray)?.lastUrl()?.let(::bigArt)
        if (key == "musicNavigationButtonRenderer") {
            val b = o.optJSONObject("clickCommand")?.optJSONObject("browseEndpoint") ?: return null
            val color = o.optJSONObject("solid")?.optLong("leftStripeColor")
            return Item(o.text("buttonText"), "", null, null, b.optString("browseId"), false, b.optString("params").ifEmpty { null }, color,
                o.optJSONObject("icon")?.optString("iconType"))
        }
        val item = if (key == "musicResponsiveListItemRenderer") {
            val cols = o.optJSONArray("flexColumns") ?: return null
            val texts = (0 until cols.length()).map { cols.getJSONObject(it).optJSONObject("musicResponsiveListItemFlexColumnRenderer")?.text("text") ?: "" }
            val videoId = o.optJSONObject("playlistItemData")?.optString("videoId")?.ifEmpty { null }
                ?: (find(cols, "watchEndpoint") as? JSONObject)?.optString("videoId")?.ifEmpty { null }
            // an album's tracks leave the artist column empty and put the play count after it: drop that, the page fills in the artist
            val sub = if (texts.size > 2 && texts[1].isBlank()) "" else texts.drop(1).filter { it.isNotBlank() }.joinToString(" • ")
            Item(texts.firstOrNull() ?: "", sub, thumb,
                videoId, browse?.optString("browseId")?.ifEmpty { null }, pageType == "MUSIC_PAGE_TYPE_ARTIST",
                artist = (1 until cols.length()).firstNotNullOfOrNull { artistOf(cols.getJSONObject(it).optJSONObject("musicResponsiveListItemFlexColumnRenderer")?.optJSONObject("text")) })
        } else {
            val watch = nav?.optJSONObject("watchEndpoint")
            val playlist = nav?.optJSONObject("watchPlaylistEndpoint")?.optString("playlistId")?.ifEmpty { null }
            Item(o.text("title"), o.text("subtitle"), thumb,
                watch?.optString("videoId")?.ifEmpty { null },
                browse?.optString("browseId")?.ifEmpty { null } ?: playlist?.let { "VL$it" },
                pageType == "MUSIC_PAGE_TYPE_ARTIST", artist = artistOf(o.optJSONObject("subtitle")))
        }
        return item.takeIf { it.title.isNotBlank() && (it.videoId != null || it.browseId != null) }
    }

    /** Large square art: YouTube Music thumbnail URLs carry their size. */
    fun bigArt(url: String) = url.replace(Regex("=w\\d+-h\\d+.*$"), "=w544-h544-l90-rj")

    private fun JSONObject.text(key: String): String = optJSONObject(key)?.let { runs(it) } ?: ""
    private fun runs(o: JSONObject): String = o.optJSONArray("runs")?.let { r -> (0 until r.length()).joinToString("") { r.getJSONObject(it).optString("text") } }
        ?: o.optString("simpleText")
    /** The part of a "Song • Artist • Album" text that links to an artist (or a channel), whatever the language. */
    private fun artistOf(text: JSONObject?): String? {
        val runs = text?.optJSONArray("runs") ?: return null
        var part = ""; var linked = false
        for (i in 0 until runs.length()) {
            val run = runs.getJSONObject(i)
            if (run.optString("text").trim() == "•") { if (linked) return part; part = ""; continue }
            part += run.optString("text")
            if (run.optJSONObject("navigationEndpoint")?.optJSONObject("browseEndpoint")?.optString("browseId")?.startsWith("UC") == true) linked = true
        }
        return part.takeIf { linked }
    }
    private fun JSONArray.lastUrl(): String? = if (length() == 0) null else getJSONObject(length() - 1).optString("url").ifEmpty { null }

    /** Every object under one of [keys], not looking inside the ones found. */
    private fun collect(node: Any?, keys: Set<String>, out: MutableList<Pair<String, JSONObject>>) {
        when (node) {
            is JSONObject -> for (k in node.keys()) {
                val v = node.get(k)
                if (k in keys && v is JSONObject) out += k to v else collect(v, keys, out)
            }
            is JSONArray -> for (i in 0 until node.length()) collect(node.get(i), keys, out)
        }
    }

    private fun find(node: Any?, key: String): Any? = findEntry(node) { it == key }

    private fun findObj(node: Any?, key: String): JSONObject? = findEntry(node) { it == key } as? JSONObject

    private fun findWhere(node: Any?, match: (String) -> Boolean): JSONObject? = findEntry(node) { match(it) } as? JSONObject

    private fun findEntry(node: Any?, match: (String) -> Boolean): Any? {
        when (node) {
            is JSONObject -> {
                for (k in node.keys()) if (match(k)) return node.get(k)
                for (k in node.keys()) findEntry(node.get(k), match)?.let { return it }
            }
            is JSONArray -> for (i in 0 until node.length()) findEntry(node.get(i), match)?.let { return it }
        }
        return null
    }
}
