package app.kasic.android

import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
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

    private val prefs get() = Solver.app.getSharedPreferences("downloads", android.content.Context.MODE_PRIVATE)
    private val saved = mutableStateMapOf<String, Song>()
    /** url -> 0..1 while downloading */
    val progress = mutableStateMapOf<String, Float>()
    /** songs downloading now, kept in prefs so a download cut off (app closed, phone low on memory) carries on at the next start */
    val active = mutableStateMapOf<String, Song>()
    private var loaded = false

    private fun load() {
        if (loaded) return
        loaded = true
        fun read(key: String, into: MutableMap<String, Song>) {
            val a = JSONArray(prefs.getString(key, "[]"))
            for (i in 0 until a.length()) a.getJSONObject(i).run { into[getString("url")] = Song(getString("title"), getString("artist"), getString("url"), optString("thumb").ifEmpty { null }, optLong("seconds")) }
        }
        read("songs", saved)
        read("pending", active)
    }

    private fun json(songs: Collection<Song>) = JSONArray(songs.map {
        JSONObject().put("url", it.url).put("title", it.title).put("artist", it.artist).put("thumb", it.thumb ?: "").put("seconds", it.seconds)
    }).toString()

    @Synchronized // songs finish on their own threads: an older list must not be written over a newer one
    private fun store() = prefs.edit().putString("songs", json(saved.values)).putString("pending", json(active.values)).apply()

    /** Carries on downloads that were cut off; called once the player is ready. */
    fun resume() { load(); active.values.toList().forEach { start(it) {} } }

    fun isSaved(url: String): Boolean { load(); return url in saved }
    fun songs(): List<Song> { load(); return saved.values.toList().reversed() }

    fun download(song: Song, onError: (String) -> Unit) {
        load()
        if (upstream == null) return onError("Player isn't ready yet: try again in a moment")
        if (song.url in progress || song.url in saved) return
        active[song.url] = song; store()
        start(song, onError)
    }

    private fun start(song: Song, onError: (String) -> Unit) {
        val up = upstream ?: return
        if (song.url in progress) return
        progress[song.url] = 0f
        thread {
            runCatching {
                val source = CacheDataSource.Factory().setCache(cache(Solver.app)).setUpstreamDataSourceFactory(up).createDataSource()
                CacheWriter(source, DataSpec(song.url.toUri()), null) { length, done, _ -> if (length > 0) progress[song.url] = done.toFloat() / length }.cache()
            }.onSuccess { active.remove(song.url); saved[song.url] = song; store() }
             .onFailure {
                android.util.Log.w("Kasic", "download failed", it)
                // no connection: keep the song and what's saved of it, and carry on at the next start
                if (isOffline(it)) onError("No connection: the download carries on next time you open Kasic")
                else { active.remove(song.url); store(); cache(Solver.app).removeResource(song.url); onError("Download failed: ${it.message}") }
            }
            progress.remove(song.url)
        }
    }

    /** Whether [e] comes from the connection, not from YouTube's answer. */
    fun isOffline(e: Throwable): Boolean = generateSequence(e) { it.cause }.take(10).any {
        it is java.net.UnknownHostException || it is java.net.SocketException || it is java.io.InterruptedIOException || it is javax.net.ssl.SSLException
    }

    fun remove(url: String) {
        load()
        saved.remove(url); store()
        thread { cache(Solver.app).removeResource(url) }
    }
}

/** Sleep timer: pause at a time, or when the current song ends. */
object Sleep {
    var at by mutableStateOf<Long?>(null)
    /** set to the playing song's id: pause once something else plays */
    var afterSong by mutableStateOf<String?>(null)
    val on get() = at != null || afterSong != null
}
