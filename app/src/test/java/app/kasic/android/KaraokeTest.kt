package app.kasic.android

import app.kasic.android.KaraokeModel.Companion.PART
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

class KaraokeTest {
    @get:Rule val dir = TemporaryFolder()

    @Test fun playsWhatIsReady() {
        // the singer is gone from the second part only
        val track = Karaoke.Track("x", 48000, PART * 3, dir.newFile()).apply { done[1] = 1 }
        val fader = Fader()
        fun play(from: Int, moments: Int): List<Int> {
            val song = ByteBuffer.allocate(moments * 4).order(ByteOrder.nativeOrder()).apply { repeat(moments * 2) { putShort(10000) }; flip() }
            val out = fader.mix(song, from.toLong(), track, true)
            return List(moments) { out.getShort(it * 4).toInt() }
        }
        val out = (0 until PART * 3 step 1000).flatMap { play(it, minOf(1000, PART * 3 - it)) }
        assertEquals(listOf(10000, 0, 0, 10000), listOf(PART - 1, PART + Fader.FADE + 9, 2 * PART - Fader.FADE - 9, 2 * PART + 9).map { out[it] })
        assertTrue("no clicks", out.zipWithNext().all { (a, b) -> kotlin.math.abs(a - b) < 20 })
        // after a jump it's in the right place at once
        fader.gone = 0f
        assertEquals(0, play(PART + 9, Fader.FADE + 9).last())
    }

    @Test fun aFinishedSongIsNeverSilence() {
        val cache = dir.newFolder()
        var time = 1_000_000L
        fun song(id: String, whole: Boolean) = Karaoke.open(cache, id, 48000, 100).also {
            File(cache, "$id.pcm").setLastModified(time); time += 10_000
            if (whole) File(cache, "$id.done").run { createNewFile(); setLastModified(time) }
            time += 10_000
        }.done[0]
        song("x", true); song("y", true); song("z", false); song("w", false)
        assertFalse(File(cache, "x.done").exists())
        assertEquals(1, song("y", true)) // still ready
        assertEquals(0, song("x", false)) // made again
        // the phone cleared the sound away, but not the mark
        File(cache, "q.done").createNewFile()
        assertEquals(0, song("q", false))
    }

    @Test fun aSkippedSongStopsLoading() {
        var asked = 0
        assertFalse(Pcm.copy(ByteArray(1 shl 20).inputStream(), java.io.ByteArrayOutputStream()) { ++asked < 3 })
        assertEquals(3, asked)
        assertTrue(Pcm.copy(ByteArray(9).inputStream(), java.io.ByteArrayOutputStream()) { true })
    }

    @Test fun onlyTheSongsOwnFaultSkipsIt() {
        assertTrue(PlaybackService.skips(2004, passing = false, failed = 0))
        assertFalse(PlaybackService.skips(2001, passing = true, failed = 0)) // no connection
        assertFalse(PlaybackService.skips(5001, passing = false, failed = 0)) // the phone's own sound output
        assertFalse(PlaybackService.skips(2004, passing = false, failed = 2)) // the third in a row
    }
}
