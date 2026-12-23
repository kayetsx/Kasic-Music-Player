package app.kasic.android

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel
import kotlin.concurrent.thread

/**
 * A whole song as plain sound, 16 bits and two ears, in a file: for chords and karaoke. It can be used while it's still being read:
 * two readers share the work, one from the start and one from [split], where the listener is.
 * [length] is in moments (a sample for each ear), a second more than the song so nothing is cut off.
 */
class Pcm(val file: File, val rate: Int, val length: Int, private val split: Int) {
    /** how far each reader has come */
    @Volatile internal var first = 0
    @Volatile internal var second = split
    @Volatile private var trouble: Throwable? = null
    /** On disk, not in the app's memory: a song is some 45 MB. */
    val sound: ByteBuffer by lazy { RandomAccessFile(file, "r").use { it.channel.map(FileChannel.MapMode.READ_ONLY, 0, file.length()) }.order(ByteOrder.nativeOrder()) }

    /** Whether the song is read between two moments. */
    fun has(from: Int, to: Int): Boolean { val end = to.coerceAtMost(length); return if (from >= split) end <= second else end <= first || first >= split && end <= second }

    /** Waits until the song is read between two moments. False once it isn't [wanted] anymore. */
    fun await(from: Int, to: Int, wanted: () -> Boolean): Boolean {
        while (!has(from, to)) { trouble?.let { throw it }; if (!wanted()) return false; Thread.sleep(50) }
        return true
    }

    /** One song on its way in. */
    private class Reading(val id: String) { @Volatile var stop = false; var done = 0; @Volatile var pcm: Pcm? = null; @Volatile var trouble: Throwable? = null }

    companion object {
        private val dir get() = File(Solver.app.cacheDir, "pcm").apply { mkdirs() }
        fun id(url: String) = url.toUri().getQueryParameter("v")?.takeIf { Regex("[A-Za-z0-9_-]{11}").matches(it) } ?: error("Not a song")
        private var reading: Reading? = null
        private const val TOO_LONG = "Only for songs up to 15 minutes"
        /** bytes: 15 minutes at 195 kbit/s; YouTube sends 130 to 165. shortcut: refuses a 12-minute song at 256 kbit/s, go by the length if YouTube ever sends those */
        private const val MOST = 22_000_000L

        /** Reads the song the way the player does: from the phone if it's there, else from YouTube. Comes back when its first sound is there; null once it isn't [wanted] anymore. */
        fun of(url: String, wanted: () -> Boolean): Pcm? {
            val r = synchronized(this) {
                val id = id(url)
                reading?.takeIf { it.id == id && it.trouble == null && it.pcm?.trouble == null && it.pcm?.file?.exists() != false } ?: Reading(id).also { new ->
                    reading?.stop = true
                    reading = new
                    whole(id)?.let { new.pcm = it } ?: thread(name = "song") { runCatching { read(url, new) }.onFailure { e ->
                        val told = if (e is java.io.IOException) IllegalStateException(friendly(e.message ?: ""), e) else e
                        new.pcm?.trouble = told; new.trouble = told
                    } }
                }
            }
            while (true) { r.pcm?.let { return it }; r.trouble?.let { throw it }; if (!wanted()) return null; Thread.sleep(50) }
        }

        private fun whole(id: String): Pcm? {
            val mark = dir.listFiles()?.firstOrNull { it.name.startsWith("$id.") && it.extension == "whole" } ?: return null
            val file = File(dir, mark.nameWithoutExtension + ".pcm").takeIf { it.exists() } ?: return null
            val length = (file.length() / 4).toInt()
            return Pcm(file, mark.name.split(".")[1].toInt(), length, 0).apply { second = length }
        }

        @OptIn(UnstableApi::class)
        private fun read(url: String, r: Reading) {
            // the song before is enough
            dir.listFiles().orEmpty().groupBy { it.name.substringBefore(".") }.values.sortedByDescending { f -> f.maxOf { it.lastModified() } }
                .filterIndexed { i, f -> i > 0 || f[0].name.startsWith(r.id) }.flatten().forEach { it.delete() }
            // a name of its own: the same song's last reading may still be on its way out, and deletes its file
            val packed = File.createTempFile("${r.id}.", ".packed", dir)
            try {
                val player = Downloads.player ?: error("The player isn't ready yet: try again in a moment")
                val all = Downloads.eachSource(url) { again ->
                    // the next source may send another format: don't splice the two
                    if (again) PlaybackService.cache(Solver.app).removeResource(url)
                    val from = player.createDataSource()
                    try {
                        // the exact check is in decode: this one keeps an hour-long mix from being downloaded for nothing
                        check(from.open(DataSpec(url.toUri())) <= MOST) { TOO_LONG }
                        packed.outputStream().use { copy({ some -> from.read(some, 0, some.size) }, it) { !r.stop } }
                    } finally { from.close() }
                }
                if (!all) return
                // from where the listener is, and from the start; from the middle when that's too near the start to help
                val at = if (Karaoke.playing == r.id) Karaoke.seconds else 0.0
                val other = java.util.concurrent.FutureTask { decode(packed, r, at, true) }
                thread(name = "song's rest") { other.run() }
                try { decode(packed, r, at, false) } catch (e: Throwable) { r.stop = true; throw e } finally { runCatching { other.get() } }
                try { other.get() } catch (e: java.util.concurrent.ExecutionException) { throw e.cause ?: e }
            } finally { packed.delete() }
        }

        /** False when it stopped halfway: not [wanted] anymore. */
        internal fun copy(from: (ByteArray) -> Int, to: java.io.OutputStream, wanted: () -> Boolean): Boolean {
            val some = ByteArray(1 shl 16)
            while (wanted()) { val n = from(some); if (n < 0) return true; to.write(some, 0, n) }
            return false
        }

        private fun decode(from: File, r: Reading, at: Double, late: Boolean) {
            val ex = MediaExtractor()
            var codec: MediaCodec? = null
            var to: RandomAccessFile? = null
            try {
                ex.setDataSource(from.path)
                val track = (0 until ex.trackCount).first { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)!!.startsWith("audio/") }
                val format = ex.getTrackFormat(track)
                val duration = format.getLong(MediaFormat.KEY_DURATION)
                check(duration < 15 * 60_000_000L) { TOO_LONG }
                ex.selectTrack(track)
                ex.seekTo(if (at > 10) (at * 1e6).toLong() else duration / 2, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                val middle = ex.sampleTime.coerceAtLeast(0)
                if (!late) ex.seekTo(0, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!).apply { configure(format, null, null, 0); start() }
                var rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                var ears = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                val info = MediaCodec.BufferInfo()
                var fed = false
                val some = java.io.ByteArrayOutputStream()
                var written = 0
                while (true) {
                    if (r.stop) return
                    // as many pieces as it takes: one by one, a song needs minutes on a slow phone
                    while (!fed) {
                        val i = codec.dequeueInputBuffer(0)
                        if (i < 0) break
                        val size = ex.readSampleData(codec.getInputBuffer(i)!!, 0)
                        fed = size < 0
                        codec.queueInputBuffer(i, 0, size.coerceAtLeast(0), ex.sampleTime.coerceAtLeast(0), if (fed) MediaCodec.BUFFER_FLAG_END_OF_STREAM else 0)
                        ex.advance()
                    }
                    val i = codec.dequeueOutputBuffer(info, 5_000)
                    if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) { rate = codec.outputFormat.getInteger(MediaFormat.KEY_SAMPLE_RATE); ears = codec.outputFormat.getInteger(MediaFormat.KEY_CHANNEL_COUNT) }
                    if (i < 0) continue
                    val sound = codec.getOutputBuffer(i)!!.apply { position(info.offset); limit(info.offset + info.size) }
                    check(ears <= 2) { "Doesn't work with this song's sound" }
                    val bytes = ByteArray(info.size).also(sound::get)
                    some.write(if (ears == 1) twice(bytes) else bytes)
                    codec.releaseOutputBuffer(i, false)
                    val last = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                    if (some.size() < 1 shl 18 && !last) continue
                    val pcm = synchronized(r) {
                        r.pcm ?: run {
                            val length = (duration * rate / 1_000_000 + rate).toInt()
                            val file = File(dir, "${r.id}.$rate.pcm")
                            RandomAccessFile(file, "rw").use { it.setLength(length * 4L) }
                            Pcm(file, rate, length, (middle * rate / 1_000_000).toInt().coerceAtMost(length)).also { r.pcm = it }
                        }
                    }
                    val out = to ?: RandomAccessFile(pcm.file, "rw").also { to = it; if (late) { written = pcm.second; it.seek(written * 4L) } }
                    val n = (some.size() / 4).coerceAtMost(pcm.length - written)
                    out.write(some.toByteArray(), 0, n * 4); some.reset()
                    written += n
                    // the reader from the start goes a little into the other's sound: a decoder needs a moment to find its feet
                    val over = last || !late && written > pcm.second.coerceAtMost(pcm.split + rate / 10)
                    if (late) pcm.second = if (over) pcm.length else written else pcm.first = if (over) pcm.split else written.coerceAtMost(pcm.split)
                    if (over) return synchronized(r) { if (++r.done == 2) File(dir, "${r.id}.$rate.whole").createNewFile() }
                }
            } finally { codec?.release(); ex.release(); to?.close() }
        }

        /** One ear's sound for both. */
        fun twice(one: ByteArray) = ByteArray(one.size * 2) { one[it / 4 * 2 + it % 2] }
    }
}
