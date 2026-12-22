package app.kasic.android

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.pow
import kotlin.math.sin

class ChordsTest {
    @Test fun hearsChords() {
        // C, Am, F, G for two seconds each, every note with overtones, then silence
        val rate = 12000
        val song = listOf(listOf(60, 64, 67), listOf(57, 60, 64), listOf(65, 69, 72), listOf(55, 59, 62), emptyList())
        val sound = FloatArray(rate * 10) { i -> song[i / (rate * 2)].sumOf { n -> (1..4).sumOf { k -> sin(2 * PI * 440 * 2.0.pow((n - 69) / 12.0) * k * i / rate) / k } }.toFloat() * 0.1f }
        val heard = Chords.find(sound, rate.toFloat())
        assertEquals(listOf("C", "Am", "F", "G", "-"), heard.map { c -> c.chord?.let(Chords::name) ?: "-" })
        heard.forEachIndexed { i, c -> assertTrue("$heard", kotlin.math.abs(c.ms - i * 2000) < 350) }
        assertEquals(emptyList<Chords.At>(), Chords.find(FloatArray(10), 12000f))
    }

    @Test fun shapesPlayTheirChord() = (0 until 24).forEach { c ->
        val (frets, fingers) = Chords.shape(c)
        val notes = frets.zip(listOf(40, 45, 50, 55, 59, 64)).filter { it.first >= 0 }.map { (it.first + it.second) % 12 }
        assertEquals(c % 12, notes.first())
        assertEquals(setOf(c % 12, (c % 12 + if (c < 12) 4 else 3) % 12, (c % 12 + 7) % 12), notes.toSet())
        assertTrue(frets.zip(fingers).all { (f, by) -> (f > 0) == (by > 0) })
    }

    @Test fun chordsFindTheirLine() {
        val all = listOf(Chords.At(0, 0), Chords.At(2000, null), Chords.At(3000, 7), Chords.At(9000, 5))
        assertEquals(listOf(0, 7), Chords.between(all, 1000, 9000).map { it.chord })
        assertEquals(listOf(0, 4, 8), listOf(500L, 2400L, 9000L).map { Chords.letter("abcdefgh", 1000, 9000, it) })
    }

    @Test fun monoGoesToBothEars() = assertArrayEquals(byteArrayOf(1, 2, 1, 2, 3, 4, 3, 4), Pcm.twice(byteArrayOf(1, 2, 3, 4)))
}
