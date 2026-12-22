package app.kasic.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionTest {
    @Test fun expectedPosition() {
        assertEquals(12_500L, Session.expectedPos(10_000, at = 1_000, playing = true, now = 3_500))
        assertEquals(10_000L, Session.expectedPos(10_000, at = 1_000, playing = false, now = 3_500)) // paused: stays
        assertEquals(10_000L, Session.expectedPos(10_000, at = 5_000, playing = true, now = 3_500)) // clock skew never goes back
    }

    @Test fun inviteLinks() {
        val t = "Ab3_-Ab3_-Ab3_-Ab3_-AB"
        assertEquals(t, Session.parseInvite("https://kasic.kaye.my.id/join#$t"))
        assertEquals(t, Session.parseInvite("kasic://join/$t"))
        assertEquals(t, Session.parseInvite("  $t\n"))
        assertEquals(t, Session.parseInvite("Listen with me on Kasic 🎧 https://kasic.kaye.my.id/join#$t"))
        assertEquals(null, Session.parseInvite("https://kasic.kaye.my.id/join#short"))
        assertEquals(null, Session.parseInvite("RKW47"))
    }

    @Test fun onlyYouTubeLinksFromOtherPhones() {
        assertTrue(Session.isWatchUrl("https://www.youtube.com/watch?v=dQw4w9WgXcQ"))
        assertFalse(Session.isWatchUrl("https://evil.example/watch?v=dQw4w9WgXcQ"))
        assertFalse(Session.isWatchUrl("https://www.youtube.com/watch?v=dQw4w9WgXcQ&x=https://evil.example"))
        assertFalse(Session.isWatchUrl("file:///sdcard/a.mp3"))
    }
}
