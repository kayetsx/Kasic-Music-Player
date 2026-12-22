package app.kasic.android

import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.HttpDataSource
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import org.schabi.newpipe.extractor.services.youtube.YoutubeParsingHelper
import android.os.Handler
import android.os.Looper
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** Keeps music playing with the screen off; Media3 adds the notification and lock-screen controls. */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        Account.init(this)
        if (Account.signedIn) Solver.warm()
        val http = DefaultHttpDataSource.Factory().setKeepPostFor302Redirects(true).setAllowCrossProtocolRedirects(true)
        // Queue items hold YouTube watch URLs; turn each into its audio stream only when the player loads it.
        val sources = ResolvingDataSource.Factory(http) { spec ->
            // only YouTube watch links: other apps can reach this player through its media session
            if (spec.uri.host?.endsWith("youtube.com") != true) throw java.io.IOException("Not a YouTube link")
            streamRequest(spec, YtMusic.streamUrl(spec.uri.toString()))
        }
        // Played songs stay on the phone (up to 512 MB), so replays and seeks start at once without asking YouTube again.
        val cached = CacheDataSource.Factory().setCache(cache(this)).setUpstreamDataSourceFactory(sources)
            .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)
        Downloads.upstream = sources
        Downloads.resume()
        // downloaded songs are read from their own store first, so they play with no connection
        val saved = CacheDataSource.Factory().setCache(Downloads.cache(this)).setUpstreamDataSourceFactory(cached).setCacheWriteDataSinkFactory(null)
        Downloads.player = saved
        val player = ExoPlayer.Builder(this, SongRenderers(this))
            .setMediaSourceFactory(DefaultMediaSourceFactory(saved))
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK) // keep loading the next song with the screen off
            .build()
        player.addListener(object : Player.Listener {
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_END_OF_MEDIA_ITEM) { Sleep.afterSong = false; player.pauseAtEndOfMediaItems = false }
            }
            override fun onMediaItemTransition(item: androidx.media3.common.MediaItem?, reason: Int) { if (reason != Player.MEDIA_ITEM_TRANSITION_REASON_REPEAT && Key.by != 0) Key.move(0) }
            /** songs in a row that couldn't be played */
            private var failed = 0
            override fun onIsPlayingChanged(isPlaying: Boolean) { if (isPlaying) failed = 0 }
            override fun onPlayerError(error: PlaybackException) {
                // YouTube refused this source (403): switch the song to the next source and carry on from the same spot
                val code = (error.cause as? HttpDataSource.InvalidResponseCodeException)?.responseCode
                val page = player.currentMediaItem?.mediaId ?: return
                if (code == 403 && YtMusic.nextSource(page)) {
                    cache(this@PlaybackService).removeResource(page) // the next source may send another format: don't splice the two
                    player.prepare() // plays on by itself, unless it was paused
                } else if (skips(error.errorCode, Downloads.isOffline(error) || YtMusic.botChecked, failed) && player.hasNextMediaItem() && !Session.listening) {
                    // this song can't be played: the queue goes on without it
                    failed++
                    android.widget.Toast.makeText(Solver.app, "Skipped ${player.mediaMetadata.title}: it can't be played", android.widget.Toast.LENGTH_SHORT).show()
                    player.seekToNextMediaItem(); player.prepare()
                }
            }
        })
        session = MediaSession.Builder(this, player).setCallback(object : MediaSession.Callback {
            override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
                if (controller.uid == android.os.Process.myUid() || controller.isTrusted) return super.onConnect(session, controller)
                // other apps: play, pause and skip only; they can't read the queue or put their own links in it
                return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                    .setAvailablePlayerCommands(Player.Commands.Builder().addAll(
                        Player.COMMAND_PLAY_PAUSE, Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_PREVIOUS,
                        Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                    ).build())
                    .setAvailableSessionCommands(androidx.media3.session.SessionCommands.EMPTY)
                    .build()
            }
        }).build()
        Session.player = player
        main.post(tick)
    }

    private val main = Handler(Looper.getMainLooper())
    /** the last song whose radio was asked for, while it stays the last in the queue */
    private var radioAsked: String? = null

    /** Sleep timer and autoplay run here, not in the screen, so they keep working with the app closed. */
    private val tick = object : Runnable {
        override fun run() {
            val p = session?.player ?: return
            Session.tick()
            Sleep.at?.let { if (System.currentTimeMillis() >= it) { p.pause(); Sleep.at = null } }
            (p as ExoPlayer).pauseAtEndOfMediaItems = Sleep.afterSong
            // on the last song of the queue, add its song radio so the music keeps going
            val url = p.currentMediaItem?.mediaId
            val id = url?.let { runCatching { it.toUri().getQueryParameter("v") }.getOrNull() }
            val last = id != null && !p.hasNextMediaItem() && p.repeatMode == Player.REPEAT_MODE_OFF && Session.role != Session.Role.GUEST
            if (!last) radioAsked = null
            else if (radioAsked != id) {
                radioAsked = id
                thread {
                    val radio = runCatching { InnerTube.radio(id!!) }
                    main.post {
                        // the listener moved on while it loaded: not for this queue
                        if (p.currentMediaItem?.mediaId != url || Session.role == Session.Role.GUEST) return@post
                        val queued = (0 until p.mediaItemCount).map { p.getMediaItemAt(it).mediaId }.toSet()
                        p.addMediaItems(radio.getOrDefault(emptyList()).map { it.toSong() }.filter { it.url !in queued }.map { it.toMediaItem() })
                    }
                    // no connection: ask again in a while, if it's still the last song
                    if (radio.isFailure) main.postDelayed({ if (radioAsked == id) radioAsked = null }, 10_000)
                }
            }
            main.postDelayed(this, 1000)
        }
    }

    private val requestNumber = AtomicInteger()

    /** Asks googlevideo for the stream the way YouTube's own clients do (as NewPipe does), or it answers 403. */
    private fun streamRequest(spec: DataSpec, url: String): DataSpec {
        android.util.Log.i("Kasic", "stream c=" + url.toUri().getQueryParameter("c") + " itag=" + url.toUri().getQueryParameter("itag") + " pos=${spec.position} len=${spec.length} pot=" + (url.contains("pot=")))
        var u = url + "&rn=" + requestNumber.getAndIncrement()
        // range goes in the URL, not a Range header; the URL then serves from that byte, so the request starts at 0
        if (spec.position > 0 || spec.length != C.LENGTH_UNSET.toLong()) {
            u += "&range=${spec.position}-" + if (spec.length != C.LENGTH_UNSET.toLong()) "${spec.position + spec.length - 1}" else ""
        }
        val headers = spec.httpRequestHeaders.toMutableMap()
        headers["TE"] = "trailers"
        if (YoutubeParsingHelper.isWebStreamingUrl(url)) {
            headers += mapOf(
                "Origin" to "https://www.youtube.com", "Referer" to "https://www.youtube.com",
                "Sec-Fetch-Dest" to "empty", "Sec-Fetch-Mode" to "cors", "Sec-Fetch-Site" to "cross-site",
            )
        }
        headers["User-Agent"] = when {
            url.toUri().getQueryParameter("c") == "TVHTML5" -> YtMusic.TV_USER_AGENT
            url in YtMusic.plainGet -> YtMusic.VISION_USER_AGENT
            YoutubeParsingHelper.isVisionOsStreamingUrl(url) -> YoutubeParsingHelper.getVisionOsUserAgent(null)
            else -> YtMusic.USER_AGENT
        }
        val b = spec.buildUpon().setUri(u.toUri()).setPosition(0).setHttpRequestHeaders(headers)
        // web players fetch with this POST; links from our own visionOS request take a plain GET
        if (url !in YtMusic.plainGet) b.setHttpMethod(DataSpec.HTTP_METHOD_POST).setHttpBody(byteArrayOf(0x78, 0))
        return b.build()
    }

    companion object {
        /** Whether to go on with the next song: the fault is this song's own (loading or reading it), and it isn't the third in a row. */
        internal fun skips(code: Int, passing: Boolean, failed: Int) = code in 2000..3999 && !passing && failed < 2

        private var cache: SimpleCache? = null

        /** One cache per process: SimpleCache refuses a second instance on the same folder. */
        @Synchronized
        fun cache(context: android.content.Context): SimpleCache = cache ?: SimpleCache(
            java.io.File(context.cacheDir, "audio"), LeastRecentlyUsedCacheEvictor(512L shl 20), StandaloneDatabaseProvider(context),
        ).also { cache = it }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        main.removeCallbacks(tick)
        Session.leave(); Session.player = null
        Karaoke.switch(false) {}; Karaoke.playing = null
        session?.run { player.release(); release() }
        session = null
        super.onDestroy()
    }
}
