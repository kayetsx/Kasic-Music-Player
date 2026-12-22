package app.kasic.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sqrt

/**
 * The chords of a song, heard from its sound on the phone, as desktop/src/chords.rs does it: 0 to 11 is major from C up, 12 to 23 minor.
 * shortcut: major and minor only, and songs tuned to A = 440 Hz; add sevenths or find the tuning if listeners miss them
 */
object Chords {
    /** From [ms] on; null where no chord stands out. */
    data class At(val ms: Long, val chord: Int?)

    /** The same chord, [key] half tones up or down. */
    fun moved(c: Int, key: Int) = c / 12 * 12 + (c % 12 + key).mod(12)

    private val NOTES = listOf("C", "C\u266F", "D", "E\u266D", "E", "F", "F\u266F", "G", "A\u266D", "A", "B\u266D", "B")
    fun name(c: Int) = NOTES[c % 12] + if (c >= 12) "m" else ""

    /** How a chord is held on a guitar, from the low E string up: the fret (-1: not played, 0: open) and the finger (0: none). */
    fun shape(c: Int): Pair<List<Int>, List<Int>> {
        fun bar(by: Int, vararg f: Int) = f.map { if (it < 0) -1 else it + by }
        return when (c) {
            0 -> listOf(-1, 3, 2, 0, 1, 0) to listOf(0, 3, 2, 0, 1, 0)
            2 -> listOf(-1, -1, 0, 2, 3, 2) to listOf(0, 0, 0, 1, 3, 2)
            4 -> listOf(0, 2, 2, 1, 0, 0) to listOf(0, 2, 3, 1, 0, 0)
            7 -> listOf(3, 2, 0, 0, 0, 3) to listOf(2, 1, 0, 0, 0, 3)
            9 -> listOf(-1, 0, 2, 2, 2, 0) to listOf(0, 0, 1, 2, 3, 0)
            14 -> listOf(-1, -1, 0, 2, 3, 1) to listOf(0, 0, 0, 2, 3, 1)
            16 -> listOf(0, 2, 2, 0, 0, 0) to listOf(0, 2, 3, 0, 0, 0)
            21 -> listOf(-1, 0, 2, 2, 1, 0) to listOf(0, 0, 2, 3, 1, 0)
            // the rest are E or A shapes behind a barre
            5, 6, 8 -> bar(c - 4, 0, 2, 2, 1, 0, 0) to listOf(1, 3, 4, 2, 1, 1)
            in 17..20 -> bar(c - 16, 0, 2, 2, 0, 0, 0) to listOf(1, 3, 4, 1, 1, 1)
            1, 3, 10, 11 -> bar((c + 3) % 12, -1, 0, 2, 2, 2, 0) to listOf(0, 1, 2, 3, 4, 1)
            else -> bar((c - 9) % 12, -1, 0, 2, 2, 1, 0) to listOf(0, 1, 3, 4, 2, 1)
        }
    }

    /** The chords from moment [start] to [end]. Blocks for a second or two. */
    fun listen(song: Pcm, start: Int = 0, end: Int = song.length): List<At> {
        // nothing above 2 kHz is needed: a quarter of the samples is enough
        val less = (song.rate / 11025).coerceAtLeast(1)
        val low = FloatArray((end.coerceAtMost(song.length) - start) / less) { i -> var sum = 0; for (k in 0 until less * 2) sum += song.sound.getShort(((start + i * less) * 2 + k) * 2); sum / (less * 2 * 32768f) }
        return find(low, song.rate.toFloat() / less).map { it.copy(ms = it.ms + start * 1000L / song.rate) } +
            // what comes after isn't known yet
            if (end < song.length) listOf(At(end * 1000L / song.rate, null)) else emptyList()
    }

    private const val WINDOW = 4096
    private const val STEP = 2048

    fun find(sound: FloatArray, rate: Float): List<At> {
        val fade = FloatArray(WINDOW) { (0.5 - 0.5 * cos(2 * PI * it / WINDOW)).toFloat() }
        // E2 to B5
        val turns = FloatArray(44) { (2 * cos(2 * PI * 440 * 2.0.pow((it + 40 - 69) / 12.0) / rate)).toFloat() }
        val fits = (0..(sound.size - WINDOW).coerceAtLeast(-1) step STEP).map { start ->
            val all = FloatArray(12); val bass = FloatArray(12)
            turns.forEachIndexed { n, turn ->
                // Goertzel's way to hear one note
                var a = 0f; var b = 0f
                for (i in 0 until WINDOW) { val x = sound[start + i] * fade[i] + turn * a - b; b = a; a = x }
                // the root of it: a loud note doesn't hide the others
                val loud = sqrt(sqrt((a * a + b * b - turn * a * b).coerceAtLeast(0f)))
                all[(n + 40) % 12] += loud
                if (n + 40 < 53) bass[(n + 40) % 12] += loud
            }
            fit(all, bass)
        }
        val out = mutableListOf<At>()
        follow(fits).forEachIndexed { i, c ->
            if (out.isEmpty() || out.last().chord != c) out += At(if (i == 0) 0 else ((i * STEP + WINDOW / 2 - STEP / 2) * 1000L / rate).toLong(), c)
        }
        return out
    }

    /** How well each chord fits, -1 to 1; the last is for no chord at all. */
    private fun fit(all: FloatArray, bass: FloatArray): FloatArray {
        for (v in listOf(all, bass)) {
            val mid = v.sum() / 12
            val size = sqrt(v.fold(0f) { s, x -> s + (x - mid) * (x - mid) })
            for (i in v.indices) v[i] = if (size > 0.02f) (v[i] - mid) / size else 0f
        }
        return FloatArray(25) { c ->
            val root = c % 12
            if (c == 24) 0.35f else (all[root] + all[(root + if (c < 12) 4 else 3) % 12] + all[(root + 7) % 12]) / 1.5f + 0.15f * bass[root]
        }
    }

    /** The likeliest way through: a chord stays until another fits clearly better for a while (Viterbi). */
    private fun follow(fits: List<FloatArray>): List<Int?> {
        val change = 1.5f
        var score = FloatArray(25)
        fun best() = score.indices.maxBy { score[it] }
        val from = fits.map { f ->
            val top = best(); val high = score[top]
            val came = IntArray(25) { if (score[it] >= high - change) it else top }
            score = FloatArray(25) { maxOf(score[it], high - change) - high + f[it] }
            came
        }
        var at = best()
        return from.asReversed().map { came -> val c = at; at = came[c]; c.takeIf { it < 24 } }.asReversed()
    }

    /** The letter of a line that's sung at [ms]; singers don't stretch a short line over a long rest. */
    fun letter(text: String, start: Long, end: Long, ms: Long): Int {
        val long = (end - start).coerceAtMost(350L * text.length).coerceAtLeast(1)
        return (text.length * (ms - start) / long).toInt().coerceIn(0, text.length)
    }

    /** The chords from [start] to [end]: the one already playing, then every change. */
    fun between(all: List<At>, start: Long, end: Long) = all.filterIndexed { i, c -> c.chord != null && c.ms < end && (all.getOrNull(i + 1)?.ms ?: Long.MAX_VALUE) > start }
}

/** How to hold the chord now, and the ones coming. */
@Composable
fun ChordStrip(chords: List<Chords.At>, pos: Long) {
    val now = chords.indexOfLast { it.ms <= pos }.coerceAtLeast(0)
    val next = chords.drop(now).filterIndexed { i, c -> i == 0 || c.chord != null }.take(4)
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        next.forEachIndexed { i, c -> c.chord?.let { Guitar(it, if (i == 0) Paper else Dim) } ?: Text("\u2013", Modifier.size(76.dp, 100.dp), color = Dim) }
    }
}

/** A chord as guitar books draw it: six strings, four frets, and which finger goes where. */
@Composable
private fun Guitar(chord: Int, ink: Color) {
    val text = rememberTextMeasurer()
    val back = Bg
    val name = Chords.name(chord)
    Canvas(Modifier.size(76.dp, 100.dp).semantics { contentDescription = name }) {
        val (frets, fingers) = Chords.shape(chord)
        val left = 14.dp.toPx(); val top = 34.dp.toPx(); val string = 10.5.dp.toPx(); val fret = 15.dp.toPx()
        fun write(s: String, at: Offset, size: Float, color: Color, bold: Boolean = true) {
            val t = text.measure(s, TextStyle(color, size.sp, if (bold) FontWeight.Bold else FontWeight.Normal, fontFamily = Sans))
            drawText(t, topLeft = at - Offset(t.size.width / 2f, t.size.height / 2f))
        }
        write(name, Offset(left + string * 2.5f, 10.dp.toPx()), 17f, ink)
        // open chords start at the nut, the others where the hand is
        val first = if (frets.any { it > 4 }) frets.filter { it > 0 }.min() else 1
        val thin = ink.copy(alpha = 0.5f)
        for (i in 0..5) drawLine(thin, Offset(left + string * i, top), Offset(left + string * i, top + fret * 4), 1.dp.toPx())
        for (i in 0..4) { val nut = i == 0 && first == 1; drawLine(if (nut) ink else thin, Offset(left, top + fret * i), Offset(left + string * 5, top + fret * i), (if (nut) 3 else 1).dp.toPx()) }
        if (first > 1) write("$first", Offset(left - 9.dp.toPx(), top + fret / 2), 10f, ink, false)
        fun spot(i: Int) = Offset(left + string * i, top + fret * (frets[i] - first + 0.5f))
        // one finger over several strings
        val bar = (0..5).filter { fingers[it] == 1 }
        if (bar.size > 1) drawLine(ink, spot(bar.first()), spot(bar.last()), 9.dp.toPx(), StrokeCap.Round)
        for (i in 0..5) {
            val over = Offset(left + string * i, top - 7.dp.toPx()); val r = 2.7.dp.toPx()
            when (frets[i]) {
                0 -> drawCircle(ink, r, over, style = Stroke(1.dp.toPx()))
                -1 -> { drawLine(ink, over - Offset(r, r), over + Offset(r, r), 1.dp.toPx()); drawLine(ink, over - Offset(r, -r), over + Offset(r, -r), 1.dp.toPx()) }
                else -> { drawCircle(ink, 5.3.dp.toPx(), spot(i)); write("${fingers[i]}", spot(i), 8f, back) }
            }
        }
    }
}
