package app.kasic.android

import org.junit.Assert.assertEquals
import org.json.JSONObject
import org.junit.Test

class LyricsTest {
    @Test fun bareTitle() {
        assertEquals("Happiness", Lyrics.bareTitle("Happiness"))
        assertEquals("Sesi Potret", Lyrics.bareTitle("Sesi Potret (feat. Ari Lesmana)"))
        assertEquals("Let It Be", Lyrics.bareTitle("Let It Be - Remastered 2009"))
        assertEquals("Cinta Dari Seberang", Lyrics.bareTitle("Cinta Dari Seberang (Live Version)"))
        assertEquals("Hannah Montana", Lyrics.bareTitle("Hannah Montana"))
    }

    @Test fun mainArtist() {
        assertEquals("eñau", Lyrics.mainArtist("eñau & Ari Lesmana"))
        assertEquals("Mala Agatha", Lyrics.mainArtist("Mala Agatha, Seto Rawon"))
        assertEquals("Rex Orange County", Lyrics.mainArtist("Rex Orange County"))
    }

    @Test fun unisonIsCredited() {
        val page = "Lyrics from Unison" to "https://unison.betterlyrics.org/song/other"
        assertEquals(listOf(page, "submitted by Ann" to "https://unison.betterlyrics.org/curator/k1"),
            Lyrics.unisonCredit(JSONObject("""{"videoId":"other","submitter":{"displayName":"Ann","keyId":"k1"}}"""), "mine"))
        assertEquals(listOf("Lyrics from Unison" to "https://unison.betterlyrics.org/song/mine"), Lyrics.unisonCredit(JSONObject("{}"), "mine"))
    }

    @Test fun theTimingMostAgreeOn() {
        fun hit(id: Int, lrc: String) = org.json.JSONObject().put("id", id).put("syncedLyrics", lrc)
        val album = "[00:00.61] I'm\n[03:24.62] And"
        val acoustic = "[00:04.75]I'm\n[03:46.41]And\n[03:50.00]"
        val hits = listOf(hit(1, album), hit(2, acoustic), hit(3, album), hit(4, "[00:04.90] I'm\n[03:46.00] And"), hit(5, acoustic))
        assertEquals(2, Lyrics.agreed(hits)!!.getInt("id"))
        assertEquals(1, Lyrics.agreed(hits.take(2))!!.getInt("id"))
        assertEquals(null, Lyrics.agreed(emptyList()))
    }

    @Test fun anotherVersionGivesOnlyItsWords() {
        val album = org.json.JSONObject().put("duration", 204).put("syncedLyrics", "[00:00.61] I'm\n[03:20.62] And")
        assertEquals(listOf(610L, 200_620L), Lyrics.pick(listOf(album), 205_000)!!.map { it.ms })
        assertEquals(listOf(LyricLine(-1, "I'm"), LyricLine(-1, "And")), Lyrics.pick(listOf(album), 245_000))
        assertEquals(null, Lyrics.pick(emptyList(), 245_000))
    }

    @Test fun formats() {
        assertEquals(listOf(LyricLine(62_500, "hello"), LyricLine(0, "")), Lyrics.parseLrc("[01:02.50] hello\n[00:00.00]\nnot a line"))
        assertEquals(62_500L, Lyrics.ttmlTime("00:01:02.500"))
        assertEquals(12_300L, Lyrics.ttmlTime("12.3s"))
        assertEquals(listOf(LyricLine(1_000, "Hi there")), Lyrics.parseTtml("""<p begin="1.0s" end="2s"><span>Hi</span> <span>there</span></p>"""))
        assertEquals("don't <3 & &lt;", Lyrics.parseTtml("""<p begin="1.0s">don&#39;t &lt;3 &#x26; &amp;lt;</p>""").single().text)
        assertEquals("한 \uD83C\uDFB5", Lyrics.parseTtml("""<p begin="1.0s">&#54620; &#x1F3B5;&#9999999;</p>""").single().text)
    }
}
