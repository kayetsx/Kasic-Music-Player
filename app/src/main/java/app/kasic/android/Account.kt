package app.kasic.android

import android.content.Context
import android.content.SharedPreferences
import android.webkit.CookieManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.security.MessageDigest

/** The signed-in Google account: its youtube.com cookies, kept on this phone only. */
object Account {
    private lateinit var prefs: SharedPreferences

    fun init(context: Context) {
        Solver.app = context.applicationContext
        if (!::prefs.isInitialized) prefs = context.applicationContext.getSharedPreferences("account", Context.MODE_PRIVATE)
    }

    var cookies: String
        get() = prefs.getString("cookies", "") ?: ""
        set(value) = prefs.edit().putString("cookies", value).apply()

    /** Google ended the sign-in: YouTube answers as if to a guest. Not saved, so the next start tries the sign-in again. */
    var ended by mutableStateOf(false)
        private set

    @Synchronized
    fun signIn(new: String): Boolean {
        cookies = new
        ended = false
        return signedIn
    }

    /** [sent] is the cookies the refused request went out with: a late reply must not end a newer sign-in. */
    @Synchronized
    fun refused(sent: String?) {
        if (sent != null && signedIn && sapisid(sent) == sapisid(cookies)) ended = true
    }

    private fun sapisid(cookies: String) = cookieMap(cookies).let { it["SAPISID"] ?: it["__Secure-3PAPISID"] }

    private fun cookieMap(cookies: String = this.cookies): Map<String, String> = cookies.split(";").mapNotNull {
        val p = it.trim().split("=", limit = 2)
        if (p.size == 2 && p[0].isNotEmpty()) p[0] to p[1] else null
    }.toMap()

    val signedIn: Boolean
        get() = !ended && sapisid(cookies) != null

    /** Cookie and SAPISIDHASH headers for an InnerTube request from [origin] (as yt-dlp builds them); empty when signed out. */
    fun authHeaders(origin: String): Map<String, String> {
        val m = cookieMap()
        if (!signedIn) return emptyMap()
        val ts = System.currentTimeMillis() / 1000
        val auth = listOf(
            "SAPISIDHASH" to (m["SAPISID"] ?: m["__Secure-3PAPISID"]),
            "SAPISID1PHASH" to m["__Secure-1PAPISID"],
            "SAPISID3PHASH" to m["__Secure-3PAPISID"],
        ).filter { it.second != null }.joinToString(" ") { (scheme, sid) -> "$scheme ${ts}_${sha1("$ts $sid $origin")}" }
        return mapOf("Cookie" to cookies, "Authorization" to auth, "X-Goog-AuthUser" to "0", "X-Origin" to origin)
    }

    /** Keep cookies YouTube rotates (Set-Cookie on API replies), or the sign-in goes stale. */
    @Synchronized // with signOut: a reply landing during sign-out must not bring the cookies back
    fun absorb(setCookies: List<String>) {
        if (!signedIn || setCookies.isEmpty()) return
        val m = cookieMap().toMutableMap()
        for (c in setCookies) {
            val p = c.substringBefore(";").split("=", limit = 2)
            if (p.size == 2 && p[1].isNotEmpty() && p[1] != "EXPIRED") m[p[0].trim()] = p[1]
        }
        cookies = m.entries.joinToString("; ") { "${it.key}=${it.value}" }
    }

    @Synchronized
    fun signOut() {
        cookies = ""
        ended = false
        CookieManager.getInstance().removeAllCookies(null)
    }

    private fun sha1(s: String) = MessageDigest.getInstance("SHA-1").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }
}
