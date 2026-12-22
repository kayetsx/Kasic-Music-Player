package app.kasic.android

import androidx.compose.runtime.mutableStateMapOf
import kotlin.concurrent.thread

/** Songs liked from Kasic: remembered on the phone, and sent to the YouTube Music account when signed in. */
object Likes {
    private val prefs get() = Solver.app.getSharedPreferences("likes", android.content.Context.MODE_PRIVATE)
    private val liked = mutableStateMapOf<String, Boolean>()
    private var loaded = false
    /** likes tapped so far */
    @Volatile private var taps = 0

    private fun load() {
        if (loaded) return
        loaded = true
        prefs.getStringSet("ids", emptySet())!!.forEach { liked[it] = true }
    }

    fun id(url: String) = url.substringAfter("v=").substringBefore("&")

    fun isLiked(url: String): Boolean { load(); return liked[id(url)] == true }

    /** Reads the account's real like status for [url] (also catches likes made outside Kasic). Blocking: call off the main thread. */
    fun sync(url: String) {
        if (!Account.signedIn) return
        load()
        val v = id(url)
        val before = taps
        val on = runCatching { InnerTube.likeStatus(v) }.getOrNull() ?: return
        if (taps != before) return // tapped while waiting: this answer is older than the tap
        if (on) liked[v] = true else liked.remove(v)
        prefs.edit().putStringSet("ids", liked.keys.toSet()).apply()
    }

    /** Flips the like; returns an error message for the account call, or null. */
    fun toggle(url: String, onError: (String) -> Unit = {}) {
        load()
        taps++
        val v = id(url)
        val on = liked[v] != true
        if (on) liked[v] = true else liked.remove(v)
        prefs.edit().putStringSet("ids", liked.keys.toSet()).apply()
        if (Account.signedIn) thread { runCatching { InnerTube.like(v, on) }.onFailure { onError(it.message ?: "Like failed") } }
    }
}
