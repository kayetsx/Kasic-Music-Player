package app.kasic.android

import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

/**
 * Finds the singer in a few seconds of sound with an MDX-Net model, after Sing in ytm-rs (github.com/grapedjuice/ytm-rs, GPL-3.0).
 * The model is UVR_MDXNET_KARA_2 from Ultimate Vocal Remover: a third lighter than the desktop app's, for phones; voices in the choir can stay.
 * shortcut: it was trained on 44.1 kHz and hears most songs at 48 kHz, so a little slowed down; resample if singers stay in too often
 */
class KaraokeModel(file: String) : AutoCloseable {
    private val env = OrtEnvironment.getEnvironment()
    private val session: OrtSession = OrtSession.SessionOptions().use { o ->
        o.setIntraOpNumThreads(Runtime.getRuntime().availableProcessors().div(2).coerceIn(2, 4))
        o.setCPUArenaAllocator(false) // slower, but gives memory back between parts
        env.createSession(file, o)
    }
    private val fft = Fft(SIZE)
    private val fade = FloatArray(SIZE) { (0.5 - 0.5 * cos(2 * PI * it / SIZE)).toFloat() }

    override fun close() = session.close()

    /** [HEARD] moments, left and right by turns, -1 to 1: the same without the singer. */
    fun rest(sound: FloatArray): FloatArray {
        val seen = ByteBuffer.allocateDirect(4 * BINS * TIMES * 4).order(ByteOrder.nativeOrder()).asFloatBuffer()
        val re = FloatArray(SIZE); val im = FloatArray(SIZE)
        for (t in 0 until TIMES) {
            for (i in 0 until SIZE) {
                // mirrored at both ends
                val a = kotlin.math.abs(t * HOP + i - SIZE / 2).let { if (it < HEARD) it else 2 * (HEARD - 1) - it }
                re[i] = sound[2 * a] * fade[i]; im[i] = sound[2 * a + 1] * fade[i]
            }
            fft.run(re, im)
            // both ears went in as one: left as the real part, right as the imaginary; the lowest three are left out, as in training
            for (k in 3 until BINS) {
                val a = re[k]; val b = im[k]; val c = re[SIZE - k]; val d = im[SIZE - k]
                seen.put(k * TIMES + t, (a + c) / 2); seen.put((BINS + k) * TIMES + t, (b - d) / 2)
                seen.put((2 * BINS + k) * TIMES + t, (b + d) / 2); seen.put((3 * BINS + k) * TIMES + t, (c - a) / 2)
            }
        }
        val out = sound.copyOf()
        val weight = FloatArray(HEARD); val voice = FloatArray(2 * HEARD)
        OnnxTensor.createTensor(env, seen, longArrayOf(1, 4, BINS.toLong(), TIMES.toLong())).use { input ->
            session.run(mapOf(session.inputNames.first() to input)).use { answer ->
                val music = (answer[0] as OnnxTensor).floatBuffer
                check(music.remaining() == 4 * BINS * TIMES) { "not this model's answer" }
                for (t in 0 until TIMES) {
                    re.fill(0f); im.fill(0f)
                    for (k in 0 until BINS) {
                        // the model gives the music: the singer is what's missing from it
                        fun v(c: Int) = ((c * BINS + k) * TIMES + t).let { seen.get(it) - music.get(it) * LOUDER }
                        val lr = v(0); val li = if (k == 0) 0f else v(1); val rr = v(2); val ri = if (k == 0) 0f else v(3)
                        re[k] = lr - ri; im[k] = li + rr
                        if (k > 0) { re[SIZE - k] = lr + ri; im[SIZE - k] = rr - li }
                    }
                    // backwards is forwards with the two parts swapped
                    fft.run(im, re)
                    for (i in 0 until SIZE) {
                        val a = t * HOP + i - SIZE / 2
                        if (a !in 0 until HEARD) continue
                        voice[2 * a] += re[i] * fade[i] / SIZE; voice[2 * a + 1] += im[i] * fade[i] / SIZE
                        weight[a] += fade[i] * fade[i]
                    }
                }
            }
        }
        for (i in out.indices) out[i] -= voice[i] / weight[i / 2].coerceAtLeast(1e-8f)
        return out
    }

    companion object {
        private const val SIZE = 5120
        private const val HOP = 1024
        private const val BINS = 2048
        private const val TIMES = 256
        private const val LOUDER = 1.065f // the model's own correction
        /** What the model hears at once, in moments. */
        const val HEARD = HOP * (TIMES - 1)
        /** It's unsure at both ends: those come from the parts beside this one. */
        const val EDGE = HOP * 8
        const val PART = HEARD - 2 * EDGE
    }
}

/** Splits sound into its tones: a Fourier transform for sizes made of twos and fives. */
class Fft(private val n: Int) {
    private val c = FloatArray(n) { cos(2 * PI * it / n).toFloat() }
    private val s = FloatArray(n) { -sin(2 * PI * it / n).toFloat() }
    private val r = FloatArray(n); private val m = FloatArray(n)

    fun run(re: FloatArray, im: FloatArray) { re.copyInto(r); im.copyInto(m); go(0, 1, re, im, 0, n) }

    private fun go(from: Int, step: Int, re: FloatArray, im: FloatArray, at: Int, size: Int) {
        if (size == 1) { re[at] = r[from]; im[at] = m[from]; return }
        val p = if (size % 2 == 0) 2 else 5
        val k = size / p
        for (q in 0 until p) go(from + q * step, step * p, re, im, at + q * k, k)
        if (p == 2) for (i in 0 until k) {
            val a = at + i; val b = a + k; val w = i * step
            val x = re[b] * c[w] - im[b] * s[w]; val y = re[b] * s[w] + im[b] * c[w]
            re[b] = re[a] - x; im[b] = im[a] - y; re[a] += x; im[a] += y
        } else {
            val x = FloatArray(p); val y = FloatArray(p)
            for (i in 0 until k) {
                for (q in 0 until p) { x[q] = re[at + i + q * k]; y[q] = im[at + i + q * k] }
                for (o in 0 until p) {
                    var a = 0f; var b = 0f
                    for (q in 0 until p) { val w = (i + o * k) * q * step % n; a += x[q] * c[w] - y[q] * s[w]; b += x[q] * s[w] + y[q] * c[w] }
                    re[at + i + o * k] = a; im[at + i + o * k] = b
                }
            }
        }
    }
}
