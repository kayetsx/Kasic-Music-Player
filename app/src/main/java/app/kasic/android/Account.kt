package app.kasic.android

import android.content.Context
import android.content.SharedPreferences
import android.webkit.CookieManager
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

    private fun cookieMap(): Map<String, String> = cookies.split(";").mapNotNull {
        val p = it.trim().split("=", limit = 2)
        if (p.size == 2 && p[0].isNotEmpty()) p[0] to p[1] else null
    }.toMap()

    val signedIn: Boolean
        get() = cookieMap().let { "SAPISID" in it || "__Secure-3PAPISID" in it }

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
        CookieManager.getInstance().removeAllCookies(null)
    }

    private fun sha1(s: String) = MessageDigest.getInstance("SHA-1").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }
}
