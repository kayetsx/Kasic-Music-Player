package app.kasic.android

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSourceInputStream
import androidx.media3.datasource.DataSpec
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel

/** A whole song as plain sound, 16 bits and two ears, in a file: for chords and karaoke. */
class Pcm(val file: File, val rate: Int) {
    /** in moments: a sample for each ear */
    val length = (file.length() / 4).toInt()
    /** On disk, not in the app's memory: a song is some 45 MB. */
    val sound: ByteBuffer by lazy { RandomAccessFile(file, "r").use { it.channel.map(FileChannel.MapMode.READ_ONLY, 0, file.length()) }.order(ByteOrder.nativeOrder()) }

    companion object {
        private val dir get() = File(Solver.app.cacheDir, "pcm").apply { mkdirs() }
        fun id(url: String) = url.toUri().getQueryParameter("v")?.takeIf { Regex("[A-Za-z0-9_-]{11}").matches(it) } ?: error("Not a song")

        /** Reads the song the way the player does: from the phone if it's there, else from YouTube. Blocks for some seconds; null once it isn't [wanted] anymore. */
        @OptIn(UnstableApi::class)
        @Synchronized
        fun of(url: String, wanted: () -> Boolean): Pcm? {
            if (!wanted()) return null
            val id = id(url)
            dir.listFiles()?.firstOrNull { it.name.startsWith("$id.") && it.extension == "pcm" }?.let { return Pcm(it, it.name.split(".")[1].toInt()) }
            dir.listFiles()?.sortedByDescending { it.lastModified() }?.drop(1)?.forEach { it.delete() } // the song before is enough
            val packed = File(dir, "packed")
            val new = File(dir, "new")
            try {
                val player = Downloads.player ?: error("The player isn't ready yet: try again in a moment")
                val whole = Downloads.eachSource(url) { again ->
                    // the next source may send another format: don't splice the two
                    if (again) PlaybackService.cache(Solver.app).removeResource(url)
                    DataSourceInputStream(player.createDataSource(), DataSpec(url.toUri())).use { from -> packed.outputStream().use { copy(from, it, wanted) } }
                }
                val rate = (if (whole) decode(packed, new, wanted) else null) ?: return null
                val done = File(dir, "$id.$rate.pcm")
                check(new.renameTo(done)) { "The phone's storage is full" }
                return Pcm(done, rate)
            } catch (e: java.io.IOException) { throw IllegalStateException(friendly(e.message ?: ""), e) }
            finally { packed.delete(); new.delete() }
        }

        /** False when it stopped halfway: not [wanted] anymore. */
        internal fun copy(from: java.io.InputStream, to: java.io.OutputStream, wanted: () -> Boolean): Boolean {
            val some = ByteArray(1 shl 16)
            while (wanted()) { val n = from.read(some); if (n < 0) return true; to.write(some, 0, n) }
            return false
        }

        /** Returns the rate; null when it isn't [wanted] anymore. */
        private fun decode(from: File, to: File, wanted: () -> Boolean): Int? {
            val ex = MediaExtractor()
            var codec: MediaCodec? = null
            try {
                ex.setDataSource(from.path)
                val track = (0 until ex.trackCount).first { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)!!.startsWith("audio/") }
                val format = ex.getTrackFormat(track)
                check(format.getLong(MediaFormat.KEY_DURATION) < 15 * 60_000_000L) { "Only for songs up to 15 minutes" }
                ex.selectTrack(track)
                codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!).apply { configure(format, null, null, 0); start() }
                var rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                var ears = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                val info = MediaCodec.BufferInfo()
                var fed = false
                to.outputStream().buffered(1 shl 16).use { out ->
                    while (true) {
                        if (!wanted()) return null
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
                        val bytes = ByteArray(info.size).also(sound::get)
                        out.write(if (ears == 1) twice(bytes) else bytes)
                        codec.releaseOutputBuffer(i, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                    }
                }
                check(ears <= 2) { "Doesn't work with this song's sound" }
                return rate
            } finally { codec?.release(); ex.release() }
        }

        /** One ear's sound for both. */
        fun twice(one: ByteArray) = ByteArray(one.size * 2) { one[it / 4 * 2 + it % 2] }
    }
}
