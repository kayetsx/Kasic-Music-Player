package app.kasic.android

import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.CacheWriter
import androidx.media3.datasource.cache.NoOpCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import org.json.JSONArray
import org.json.JSONObject
import kotlin.concurrent.thread

/** Songs saved for offline: kept apart from the play cache, so they are never evicted. */
@OptIn(UnstableApi::class)
object Downloads {
    private var cache: SimpleCache? = null

    /** One per process: SimpleCache refuses a second instance on the same folder. */
    @Synchronized
    fun cache(ctx: android.content.Context): SimpleCache = cache ?: SimpleCache(
        java.io.File(ctx.filesDir, "downloads"), NoOpCacheEvictor(), StandaloneDatabaseProvider(ctx),
    ).also { cache = it }

    /** The player's resolving source (watch URL -> stream), set by [PlaybackService]. */
    var upstream: DataSource.Factory? = null
    /** All the ways the player gets a song: saved, played before, or from YouTube. Set by [PlaybackService]. */
    @Volatile var player: DataSource.Factory? = null

    private val prefs get() = Solver.app.getSharedPreferences("downloads", android.content.Context.MODE_PRIVATE)
    /** oldest first */
    private val saved = mutableStateListOf<Song>()
    /** url -> 0..1 while downloading */
    val progress = mutableStateMapOf<String, Float>()
    /** songs downloading now, kept in prefs so a download cut off (app closed, phone low on memory) starts again at the next start */
    val active = mutableStateMapOf<String, Song>()
    private var loaded = false

    private fun load() {
        if (loaded) return
        loaded = true
        fun read(key: String): List<Song> {
            val a = JSONArray(prefs.getString(key, "[]"))
            return (0 until a.length()).map { i -> a.getJSONObject(i).run { Song(getString("title"), getString("artist"), getString("url"), optString("thumb").ifEmpty { null }, optLong("seconds")) } }
        }
        saved += read("songs")
        read("pending").forEach { active[it.url] = it }
    }

    private fun json(songs: Collection<Song>) = JSONArray(songs.map {
        JSONObject().put("url", it.url).put("title", it.title).put("artist", it.artist).put("thumb", it.thumb ?: "").put("seconds", it.seconds)
    }).toString()

    @Synchronized // songs finish on their own threads: an older list must not be written over a newer one
    private fun store() = prefs.edit().putString("songs", json(saved.toList())).putString("pending", json(active.values)).apply()

    /** Starts again the downloads that were cut off; called once the player is ready. */
    fun resume() { load(); active.values.toList().forEach { start(it) {} } }

    fun isSaved(url: String): Boolean { load(); return saved.any { it.url == url } }
    fun songs(): List<Song> { load(); return saved.toList().reversed() }

    fun download(song: Song, onError: (String) -> Unit) {
        load()
        if (upstream == null) return onError("Player isn't ready yet: try again in a moment")
        if (song.url in progress || isSaved(song.url)) return
        active[song.url] = song; store()
        start(song, onError)
    }

    private fun start(song: Song, onError: (String) -> Unit) {
        val up = upstream ?: return
        if (song.url in progress) return
        progress[song.url] = 0f
        thread {
            // always from the beginning: the rest could come from another source in another format, and the two don't join up
            runCatching { eachSource(song.url) { cache(Solver.app).removeResource(song.url); fetch(song.url, up) } }.onSuccess { active.remove(song.url); saved.add(song); store() }
             .onFailure {
                android.util.Log.w("Kasic", "download failed", it)
                // no connection: remember the song and start again next time
                if (isOffline(it)) onError("No connection: the download starts again next time you open Kasic")
                else if (YtMusic.botChecked) onError("YouTube asks for a bot check: the download starts again next time you open Kasic")
                else { active.remove(song.url); store(); cache(Solver.app).removeResource(song.url); onError("Download failed: ${it.message}") }
            }
            progress.remove(song.url)
        }
    }

    private fun fetch(url: String, up: DataSource.Factory) {
        val source = CacheDataSource.Factory().setCache(cache(Solver.app)).setUpstreamDataSourceFactory(up).createDataSource()
        CacheWriter(source, DataSpec(url.toUri()), null) { length, done, _ -> if (length > 0) progress[url] = done.toFloat() / length }.cache()
    }

    /** Does [job] with each source in turn, as long as YouTube refuses them, like the player does. It hears whether this is a new try. */
    fun <T> eachSource(url: String, job: (again: Boolean) -> T): T {
        var tries = 0
        while (true) {
            val at = YtMusic.source(url)
            try { return job(tries > 0) } catch (e: Exception) {
                // the player may have moved on to the next one meanwhile: then that one gets its turn
                if (!isRefused(e) || ++tries == 2 * YtMusic.SOURCES || YtMusic.source(url) == at && !YtMusic.nextSource(url)) throw e
            }
        }
    }

    private fun isRefused(e: Throwable) = generateSequence(e) { it.cause }.take(10).any { it is HttpDataSource.InvalidResponseCodeException && it.responseCode == 403 }

    /** Whether [e] comes from the connection, not from YouTube's answer. */
    fun isOffline(e: Throwable): Boolean = generateSequence(e) { it.cause }.take(10).any {
        it is java.net.UnknownHostException || it is java.net.SocketException || it is java.io.InterruptedIOException || it is javax.net.ssl.SSLException
    }

    fun remove(url: String) {
        load()
        saved.removeAll { it.url == url }; store()
        thread { cache(Solver.app).removeResource(url) }
    }
}

/** Sleep timer: pause at a time, or when the current song ends. */
object Sleep {
    var at by mutableStateOf<Long?>(null)
    /** pause when the current song ends */
    var afterSong by mutableStateOf(false)
    val on get() = at != null || afterSong
}
