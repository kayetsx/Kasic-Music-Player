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

    @Test fun artOnlyFromYouTubeImageHosts() {
        assertTrue(Session.isArtUrl("https://i.ytimg.com/vi/aaaaaaaaaaa/mqdefault.jpg"))
        assertTrue(Session.isArtUrl("https://yt3.googleusercontent.com/abc=w544"))
        assertTrue(Session.isArtUrl("https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"))
        assertTrue(Session.isArtUrl("https://yt3.ggpht.com/abc=s88"))
        assertFalse(Session.isArtUrl("https://doc-00-docs.googleusercontent.com/x.jpg")) // anyone can upload there
        assertFalse(Session.isArtUrl("https://i.ytimg.com@evil.example/x.jpg"))
        assertFalse(Session.isArtUrl("http://i.ytimg.com/x.jpg"))
        assertFalse(Session.isArtUrl("https://evil.example/ytimg.com.jpg"))
        assertFalse(Session.isArtUrl("https://ytimg.com.evil.example/x.jpg"))
        assertFalse(Session.isArtUrl("https://notytimg.com/x.jpg"))
    }

    @Test fun guestFollowsHost() {
        val q = listOf("a", "b", "c")
        assertEquals(Session.Plan.KEEP, Session.plan(q, q, 1, 5_000, 1, 5_300))
        assertEquals(Session.Plan.SEEK, Session.plan(q, q, 1, 5_000, 1, 5_500)) // drifted
        assertEquals(Session.Plan.SEEK, Session.plan(q, q, 0, 5_000, 1, 5_000)) // other song
        assertEquals(Session.Plan.REPLACE, Session.plan(q + "d", q, 1, 5_000, 1, 5_000))
        assertEquals(Session.Plan.REPLACE, Session.plan(emptyList(), q, 0, 0, 0, 0))
    }

    @Test fun longQueuesGoInBlocks() {
        assertEquals(0..2, Session.block(1, 3))
        assertEquals(0..99, Session.block(99, 1000))
        assertEquals(600..699, Session.block(600, 1000))
        assertEquals(1000..1004, Session.block(1004, 1005))
        assertTrue(Session.block(0, 0).isEmpty())
    }

    @Test fun onlyYouTubeLinksFromOtherPhones() {
        assertTrue(Session.isWatchUrl("https://www.youtube.com/watch?v=dQw4w9WgXcQ"))
        assertFalse(Session.isWatchUrl("https://evil.example/watch?v=dQw4w9WgXcQ"))
        assertFalse(Session.isWatchUrl("https://www.youtube.com/watch?v=dQw4w9WgXcQ&x=https://evil.example"))
        assertFalse(Session.isWatchUrl("file:///sdcard/a.mp3"))
    }
}
