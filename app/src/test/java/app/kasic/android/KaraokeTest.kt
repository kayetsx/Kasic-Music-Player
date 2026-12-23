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

    /** Plays a song while a phone of this pace works on it: which parts still had their singer. */
    private fun sung(pace: Double, parts: Int = 48): List<Int> {
        val ready = DoubleArray(parts) { Double.MAX_VALUE }
        var time = 0.0; var known = 1.0; var last = -1
        while (ready.any { it == Double.MAX_VALUE }) {
            val part = Karaoke.next(ready.indices.filter { ready[it] == Double.MAX_VALUE }, parts, time.toInt().coerceAtMost(parts - 1), known, last)
            val took = pace * (if (part % 2 == 0) 0.95 else 1.05)
            time += took; ready[part] = time
            known = if (last < 0) took else (known + took) / 2; last = part
        }
        return ready.indices.filter { ready[it] > it }
    }

    @Test fun theSingerLeavesOnceAndStaysAway() {
        assertEquals(listOf(0), sung(0.6).filter { it > 0 }.ifEmpty { listOf(0) })
        for (pace in listOf(1.2, 1.6, 2.4)) {
            val still = sung(pace)
            // at best 1 / pace of the song can be without them
            assertTrue("$pace: $still", still.last() < 48 - 48 / pace + 6)
            // the second part it makes is a guess: the first told how fast the phone is
            assertTrue("$pace comes back: $still", still.zipWithNext().count { (a, b) -> b - a > 1 } <= 1)
        }
    }

    @Test fun aSongIsReadFromTwoPlaces() {
        val song = Pcm(dir.newFile(), 48000, 1000, 400)
        song.first = 100; song.second = 600
        assertEquals(listOf(true, false, true, false, false), listOf(song.has(0, 100), song.has(50, 101), song.has(400, 600), song.has(500, 601), song.has(90, 410)))
        song.first = 400
        assertTrue(song.has(90, 410) && !song.has(0, 2000))
        song.second = 1000
        assertTrue(song.has(-50, 2000))
    }

    @Test fun chordsOfAPartEndWithIt() {
        val song = Pcm(dir.newFile().apply { writeBytes(ByteArray(11025 * 4 * 4)) }, 11025, 11025 * 4, 0)
        assertEquals(Chords.At(3000, null), Chords.listen(song, 11025, 11025 * 3).last())
        assertEquals(0L, Chords.listen(song).last().ms)
    }

    @Test fun aSkippedSongStopsLoading() {
        var asked = 0
        assertFalse(Pcm.copy(ByteArray(1 shl 20).inputStream()::read, java.io.ByteArrayOutputStream()) { ++asked < 3 })
        assertEquals(3, asked)
        assertTrue(Pcm.copy(ByteArray(9).inputStream()::read, java.io.ByteArrayOutputStream()) { true })
    }

    @Test fun onlyTheSongsOwnFaultSkipsIt() {
        assertTrue(PlaybackService.skips(2004, passing = false, failed = 0))
        assertFalse(PlaybackService.skips(2001, passing = true, failed = 0)) // no connection
        assertFalse(PlaybackService.skips(5001, passing = false, failed = 0)) // the phone's own sound output
        assertFalse(PlaybackService.skips(2004, passing = false, failed = 2)) // the third in a row
    }
}
