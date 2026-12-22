package app.kasic.android

import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

class FftTest {
    @Test fun findsTonesAndGoesBack() = listOf(40, 48).forEach { n -> check(n) }

    private fun check(n: Int) {
        val f = Fft(n)
        val a = FloatArray(n) { ((it * 7) % 11 - 5).toFloat() }; val b = FloatArray(n) { ((it * 3) % 7 - 3).toFloat() }
        val re = a.copyOf(); val im = b.copyOf()
        f.run(re, im)
        for (k in 0 until n) {
            // the slow way, by the definition
            assertEquals((0 until n).sumOf { a[it] * cos(2 * PI * k * it / n) + b[it] * sin(2 * PI * k * it / n) }, re[k].toDouble(), 1e-3)
            assertEquals((0 until n).sumOf { b[it] * cos(2 * PI * k * it / n) - a[it] * sin(2 * PI * k * it / n) }, im[k].toDouble(), 1e-3)
        }
        f.run(im, re)
        for (i in 0 until n) { assertEquals(a[i], re[i] / n, 1e-4f); assertEquals(b[i], im[i] / n, 1e-4f) }
    }
}
