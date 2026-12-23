package app.kasic.android

import androidx.compose.runtime.mutableStateMapOf
import kotlin.concurrent.thread

/** Songs liked from Kasic: remembered on the phone, and sent to the YouTube Music account when signed in. */
object Likes {
    private val prefs get() = Solver.app.getSharedPreferences("likes", android.content.Context.MODE_PRIVATE)
    private val liked = mutableStateMapOf<String, Boolean>()
    /** liked while signed out: the account doesn't know them yet */
    private val unsent = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private var loaded = false
    /** likes tapped so far */
    @Volatile private var taps = 0

    private fun load() {
        if (loaded) return
        loaded = true
        val ids = prefs.getStringSet("ids", emptySet())!!
        ids.forEach { liked[it] = true }
        // versions up to 0.5.2 didn't keep them apart: signed out, count them all as unsent
        unsent += prefs.getStringSet("unsent", null) ?: if (Account.signedIn) emptySet() else ids
        store()
    }

    private fun store() = prefs.edit().putStringSet("ids", liked.keys.toSet()).putStringSet("unsent", unsent.toSet()).apply()

    /** Hands the account the likes made while signed out. Main thread; the sending goes on beside it. */
    fun send() {
        load()
        if (!Account.signedIn || unsent.isEmpty()) return
        thread {
            // what fails stays for the next start; an unlike meanwhile takes it out
            runCatching { for (v in unsent.toList()) if (v in unsent) { InnerTube.like(v, true); unsent -= v } }
            store()
        }
    }

    fun id(url: String) = url.substringAfter("v=").substringBefore("&")

    fun isLiked(url: String): Boolean { load(); return liked[id(url)] == true }

    /** Reads the account's real like status for [url] (also catches likes made outside Kasic). Blocking: call off the main thread. */
    fun sync(url: String) {
        if (!Account.signedIn) return
        load()
        val v = id(url)
        if (v in unsent) return // the account's answer would take the heart away
        val before = taps
        val on = runCatching { InnerTube.likeStatus(v) }.getOrNull() ?: return
        if (taps != before) return // tapped while waiting: this answer is older than the tap
        if (on) liked[v] = true else liked.remove(v)
        store()
    }

    /** Flips the like; returns an error message for the account call, or null. */
    fun toggle(url: String, onError: (String) -> Unit = {}) {
        load()
        taps++
        val v = id(url)
        val on = liked[v] != true
        if (on) liked[v] = true else liked.remove(v)
        if (on && !Account.signedIn) unsent += v else unsent -= v
        store()
        if (Account.signedIn) thread { runCatching { InnerTube.like(v, on) }.onFailure { onError(it.message ?: "Like failed") } }
    }
}
