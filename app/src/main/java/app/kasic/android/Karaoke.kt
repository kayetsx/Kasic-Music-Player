package app.kasic.android

import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.Process
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.Format
import androidx.media3.common.Timeline
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.audio.AudioRendererEventListener
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.MediaCodecAudioRenderer
import androidx.media3.exoplayer.mediacodec.MediaCodecAdapter
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.source.MediaSource
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel
import java.security.MessageDigest
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicIntegerArray
import kotlin.concurrent.thread

/** The song without its singer, made on the phone a part at a time. What's ready plays; the rest still has the singer. */
object Karaoke {
    /** A song's version without the singer, as far as it's done, in a file as big as the song. */
    class Track(val id: String, val rate: Int, length: Int, val file: File) {
        val done = AtomicIntegerArray((length + KaraokeModel.PART - 1) / KaraokeModel.PART)
        private val sound = RandomAccessFile(file, "rw").use { it.setLength(length * 4L); it.channel.map(FileChannel.MapMode.READ_ONLY, 0, length * 4L) }.order(ByteOrder.nativeOrder())
        fun ready(moment: Long) = moment >= 0 && moment / KaraokeModel.PART < done.length() && done[(moment / KaraokeModel.PART).toInt()] == 1
        fun get(moment: Long, ear: Int): Short = sound.getShort(((moment * 2 + ear) * 2).toInt())
        /** past the end counts as ready: there's nothing left to wait for */
        fun has(moment: Long) = moment * 4 + 3 < sound.capacity() && ready(moment)
    }

    var on by mutableStateOf(false); private set
    /** What to show while it works: a percentage, or null. */
    var progress by mutableStateOf<Int?>(null); private set

    @Volatile var track: Track? = null; private set
    /** What the player sends to the speaker now, and where in it: set by [SongRenderer]. */
    @Volatile var playing: String? = null
    @Volatile var moment = 0L
    @Volatile var seconds = 0.0
    @Volatile private var wanted = 0

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val dir get() = File(Solver.app.filesDir, "karaoke").apply { mkdirs() }
    private val model get() = File(dir, "9662.onnx")
    private const val URL = "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR_MDXNET_3_9662.onnx"
    private const val SUM = "e02220e80d8253f4c2209f8924298b2b686bbdf2868b788ff5500fb9bd94aadc"
    private const val BYTES = 29_704_436L
    val installed get() = model.exists()

    fun switch(to: Boolean, tell: (String) -> Unit) {
        on = to; wanted++; progress = null
        if (!to) return
        val mine = wanted
        thread(name = "karaoke") {
            val worker = Worker()
            try { if (!installed) install { mine == wanted }; while (mine == wanted) song(worker) { mine == wanted } }
            catch (e: Throwable) {
                android.util.Log.w("Kasic", "karaoke", e)
                main.post { if (mine == wanted) { switch(false) {}; tell(e.message ?: "Karaoke stopped") } }
            } finally { worker.close() }
        }
    }

    private fun show(percent: Int?) = main.post { if (on) progress = percent }

    /** Works on the song that plays, until it's done or another one plays. */
    private fun song(worker: Worker, wanted: () -> Boolean) {
        val id = playing ?: return Thread.sleep(300)
        val current = { wanted() && playing == id }
        val cache = File(Solver.app.cacheDir, "karaoke").apply { mkdirs() }
        if (track?.id != id) show(0)
        val pcm = Pcm.of("https://www.youtube.com/watch?v=$id", current) ?: return
        val t = track?.takeIf { it.id == id } ?: open(cache, id, pcm.rate, pcm.length).also { track = it }
        val parts = t.done.length()
        // how long a part takes to make, against how long it plays
        var pace = 1.0; var last = -1
        while (current()) {
            val left = (0 until parts).filter { t.done[it] == 0 }
            show(if (left.isEmpty()) null else 100 * (parts - left.size) / parts)
            if (left.isEmpty()) { File(cache, "$id.done").createNewFile(); while (current()) Thread.sleep(300); return }
            val part = next(left, parts, (moment / KaraokeModel.PART).toInt(), pace, last)
            if (!pcm.await(part * KaraokeModel.PART - KaraokeModel.EDGE, (part + 1) * KaraokeModel.PART + KaraokeModel.EDGE, current)) return
            val began = System.nanoTime()
            worker.make(model, pcm.file, t.file, part, wanted)
            if (!wanted()) return
            val took = (System.nanoTime() - began) / 1e9 * t.rate / KaraokeModel.PART
            pace = if (last < 0) took else (pace + took) / 2
            last = part
            t.done[part] = 1
        }
    }

    /**
     * Which of the parts that are [left] to make next, while part [now] plays. A phone slower than the music starts as far ahead as it must
     * for the singer to stay away from there to the end; what's before that comes last, for the next time.
     */
    internal fun next(left: List<Int>, parts: Int, now: Int, pace: Double, last: Int): Int {
        val soon = now + pace.toInt()
        val from = maxOf(soon, kotlin.math.ceil(parts + 1 - (parts - now) / pace).toInt())
        // no holes: goes on where it was, unless that's far from where it should be
        if (last + 1 in maxOf(soon, from - 3)..from + 3 && last + 1 in left) return last + 1
        return left.firstOrNull { it >= from } ?: left.first()
    }

    /** The song as far as it was made before. The last three songs stay ready. */
    internal fun open(cache: File, id: String, rate: Int, length: Int): Track {
        // a song's files go together: its mark without its sound would play as silence
        cache.listFiles().orEmpty().groupBy { it.nameWithoutExtension }.minus(id).values.sortedByDescending { f -> f.maxOf { it.lastModified() } }.drop(2).flatten().forEach { it.delete() }
        val sound = File(cache, "$id.pcm"); val mark = File(cache, "$id.done")
        val whole = mark.exists() && sound.length() == length * 4L
        if (!whole) mark.delete()
        return Track(id, rate, length, sound).also { t -> if (whole) for (i in 0 until t.done.length()) t.done[i] = 1 }
    }

    private fun install(wanted: () -> Boolean) {
        dir.listFiles()?.forEach { it.delete() } // half a download, or the model of the version before
        val new = File(dir, "new")
        val sum = MessageDigest.getInstance("SHA-256")
        val http = OkHttpClient.Builder().readTimeout(30, TimeUnit.SECONDS).build()
        http.newCall(Request.Builder().url(URL).build()).execute().use { r ->
            check(r.isSuccessful) { "Karaoke couldn't be downloaded. Try again later" }
            new.outputStream().use { out ->
                val from = r.body!!.byteStream(); val some = ByteArray(1 shl 16); var got = 0L
                while (true) {
                    if (!wanted()) return
                    val n = from.read(some); if (n < 0) break
                    out.write(some, 0, n); sum.update(some, 0, n); got += n
                    check(got <= BYTES) { "Karaoke's download arrived damaged. Try again" }
                    show((got * 99 / BYTES).toInt())
                }
            }
        }
        // under its own name only once it's whole
        check(sum.digest().joinToString("") { "%02x".format(it) } == SUM && new.renameTo(model)) { "Karaoke's download arrived damaged. Try again" }
    }

    /** The other process, where the model runs. */
    private class Worker : ServiceConnection, AutoCloseable {
        private val answers = LinkedBlockingQueue<String>()
        private val ears = HandlerThread("karaoke answers").apply { start() }
        private val hear = Messenger(Handler(ears.looper) { m -> answers.put(m.data.getString("trouble").orEmpty()); true })
        @Volatile private var say: Messenger? = null
        private val bound = Solver.app.bindService(Intent(Solver.app, KaraokeService::class.java), this, Context.BIND_AUTO_CREATE)

        override fun onServiceConnected(name: ComponentName, binder: IBinder) { say = Messenger(binder) }
        override fun onServiceDisconnected(name: ComponentName) { say = null; answers.put("This phone doesn't have enough free memory for karaoke") }

        fun make(model: File, from: File, to: File, part: Int, wanted: () -> Boolean) {
            while (say == null) { if (!wanted()) return; Thread.sleep(50) }
            answers.clear()
            say?.send(Message.obtain().apply { replyTo = hear; arg1 = part; data = Bundle().apply { putString("model", model.path); putString("from", from.path); putString("to", to.path) } })
            while (wanted()) { val trouble = answers.poll(200, TimeUnit.MILLISECONDS) ?: continue; check(trouble.isEmpty()) { trouble }; return }
        }

        override fun close() { if (bound) runCatching { Solver.app.unbindService(this) }; ears.quit() }
    }
}

/** Runs the model in a process of its own: it takes hundreds of MB, and a phone short of memory then ends this and not the music. */
class KaraokeService : Service() {
    private var model: KaraokeModel? = null
    private val work = HandlerThread("karaoke", Process.THREAD_PRIORITY_LESS_FAVORABLE).apply { start() }
    private val door by lazy {
        Messenger(Handler(work.looper) { m ->
            val trouble = runCatching { make(m.data, m.arg1) }.exceptionOrNull()?.let { android.util.Log.w("Kasic", "karaoke part", it); "Karaoke doesn't work on this phone" }
            runCatching { m.replyTo.send(Message.obtain().apply { data = Bundle().apply { putString("trouble", trouble) } }) }
            true
        })
    }

    override fun onBind(intent: Intent): IBinder = door.binder

    private fun make(b: Bundle, part: Int) {
        val model = model ?: KaraokeModel(b.getString("model")!!).also { model = it }
        val heard = FloatArray(KaraokeModel.HEARD * 2)
        val began = System.nanoTime()
        RandomAccessFile(b.getString("from")!!, "r").use { f ->
            val start = part.toLong() * KaraokeModel.PART - KaraokeModel.EDGE
            val skip = (-start).coerceAtLeast(0).toInt()
            val size = ((f.length() / 4 - start.coerceAtLeast(0)).coerceAtMost((KaraokeModel.HEARD - skip).toLong())).toInt()
            val bytes = ByteArray(size * 4)
            f.seek(start.coerceAtLeast(0) * 4); f.readFully(bytes)
            val sound = ByteBuffer.wrap(bytes).order(ByteOrder.nativeOrder()).asShortBuffer()
            for (i in 0 until size * 2) heard[skip * 2 + i] = sound[i] / 32768f
        }
        val rest = model.rest(heard)
        RandomAccessFile(b.getString("to")!!, "rw").use { f ->
            val at = part.toLong() * KaraokeModel.PART * 4
            val size = (f.length() - at).coerceAtMost(KaraokeModel.PART * 4L).toInt()
            val out = ByteBuffer.allocate(size).order(ByteOrder.nativeOrder())
            for (i in 0 until size / 2) out.putShort((rest[KaraokeModel.EDGE * 2 + i].coerceIn(-1f, 1f) * 32767).toInt().toShort())
            f.seek(at); f.write(out.array())
        }
        android.util.Log.i("Kasic", "karaoke part $part in ${(System.nanoTime() - began) / 1_000_000} ms")
    }

    /** Karaoke is off: all of its memory goes back to the phone at once. */
    override fun onDestroy() { super.onDestroy(); Process.killProcess(Process.myPid()) }
}

/** Plays a song without its singer where [Karaoke] has it ready, and fades between the two. */
@OptIn(UnstableApi::class)
class SongRenderer(context: Context, codecs: MediaCodecAdapter.Factory, selector: MediaCodecSelector, fallback: Boolean, handler: Handler?, listener: AudioRendererEventListener?, sink: AudioSink) :
    MediaCodecAudioRenderer(context, codecs, selector, fallback, handler, listener, sink) {
    /** The next song is read before this one ends: which song each stream is, by its offset. */
    private val songs = LinkedHashMap<Long, String>()
    /** The buffer the speaker hasn't fully taken yet: it wants the same one again. */
    private var held: ByteBuffer? = null
    private var heldAt = 0L
    private val fader = Fader()

    override fun onStreamChanged(formats: Array<Format>, startPositionUs: Long, offsetUs: Long, mediaPeriodId: MediaSource.MediaPeriodId) {
        super.onStreamChanged(formats, startPositionUs, offsetUs, mediaPeriodId)
        val t = timeline
        if (t.getIndexOfPeriod(mediaPeriodId.periodUid) < 0) return
        val item = t.getWindow(t.getPeriodByUid(mediaPeriodId.periodUid, Timeline.Period()).windowIndex, Timeline.Window()).mediaItem
        runCatching { Pcm.id(item.mediaId) }.onSuccess { songs[offsetUs] = it }
        while (songs.size > 4) songs.remove(songs.keys.first())
    }

    override fun onPositionReset(positionUs: Long, joining: Boolean) { held = null; fader.gone = 0f; super.onPositionReset(positionUs, joining) }

    override fun processOutputBuffer(
        positionUs: Long, elapsedRealtimeUs: Long, codec: MediaCodecAdapter?, buffer: ByteBuffer?, bufferIndex: Int, bufferFlags: Int, sampleCount: Int,
        bufferPresentationTimeUs: Long, isDecodeOnlyBuffer: Boolean, isLastBuffer: Boolean, format: Format,
    ): Boolean {
        if (buffer != null && !isDecodeOnlyBuffer && (held == null || heldAt != bufferPresentationTimeUs)) {
            held = without(buffer, bufferPresentationTimeUs, format); heldAt = bufferPresentationTimeUs
        }
        val taken = super.processOutputBuffer(positionUs, elapsedRealtimeUs, codec, if (isDecodeOnlyBuffer) buffer else held ?: buffer, bufferIndex, bufferFlags, sampleCount, bufferPresentationTimeUs, isDecodeOnlyBuffer, isLastBuffer, format)
        if (taken) held = null
        return taken
    }

    private fun without(buffer: ByteBuffer, us: Long, format: Format): ByteBuffer {
        val id = songs[outputStreamOffsetUs] ?: return buffer
        val at = (us - outputStreamOffsetUs) * format.sampleRate / 1_000_000
        Karaoke.playing = id; Karaoke.moment = at; Karaoke.seconds = at.toDouble() / format.sampleRate
        val track = Karaoke.track?.takeIf { it.id == id && it.rate == format.sampleRate && format.channelCount == 2 }
        if (track == null || (!Karaoke.on && fader.gone == 0f)) { fader.gone = 0f; return buffer }
        return fader.mix(buffer, at, track, Karaoke.on)
    }
}

/** Goes over to the version without the singer and back, softly. */
class Fader {
    /** how far it has gone over, 0 to 1 */
    var gone = 0f

    /** [buffer] is the song from moment [start] on, 16 bits and two ears. */
    fun mix(buffer: ByteBuffer, start: Long, track: Karaoke.Track, on: Boolean): ByteBuffer {
        var at = start
        val from = buffer.duplicate().order(ByteOrder.nativeOrder())
        val out = ByteBuffer.allocateDirect(from.remaining()).order(ByteOrder.nativeOrder())
        while (from.remaining() >= 4) {
            val here = track.has(at)
            // fades out before a part that isn't there yet
            gone = if (!here) 0f else (gone + (if (on && track.ready(at + FADE)) 1f else -1f) / FADE).coerceIn(0f, 1f)
            for (ear in 0..1) { val x = from.getShort(); out.putShort(if (gone == 0f) x else (x + (track.get(at, ear) - x) * gone).toInt().toShort()) }
            at++
        }
        out.flip()
        return out
    }

    companion object { const val FADE = 2205 }
}

/** The usual players of sound, with ours in the place of Media3's. */
@OptIn(UnstableApi::class)
class SongRenderers(context: Context) : DefaultRenderersFactory(context) {
    override fun buildAudioRenderers(context: Context, extensionRendererMode: Int, mediaCodecSelector: MediaCodecSelector, enableDecoderFallback: Boolean, audioSink: AudioSink, eventHandler: Handler, eventListener: AudioRendererEventListener, out: ArrayList<Renderer>) {
        out += SongRenderer(context, codecAdapterFactory, mediaCodecSelector, enableDecoderFallback, eventHandler, eventListener, audioSink)
    }
}
