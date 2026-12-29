package app.kasic.android

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Real replies from YouTube Music (signed out, in Spanish, December 2026), cut down to a few songs each. */
class InnerTubeTest {
    private fun reply(name: String) = JSONObject(javaClass.getResource("/$name.json")!!.readText())

    @Test fun anEndedSignInIsAnsweredAsAGuest() {
        fun answer(v: String) = org.json.JSONObject("""{"responseContext":{"serviceTrackingParams":[{"service":"CSI"},{"service":"GFEEDBACK","params":[{"key":"x","value":"0"},{"key":"logged_in","value":"$v"}]}]}}""")
        assertTrue(InnerTube.toGuest(answer("0")))
        assertTrue(!InnerTube.toGuest(answer("1")) && !InnerTube.toGuest(org.json.JSONObject()))
    }

    @Test fun album() {
        val page = InnerTube.parsePage(reply("album"))
        assertTrue(page.title, page.title.startsWith("Abbey Road"))
        assertEquals("The Beatles", page.byline)
        val songs = page.shelves.first { it.kind == ShelfKind.LIST }.items.filter { it.isSong }
        assertEquals(3, songs.size)
        assertEquals("Come Together (2019 Mix)", songs[0].title)
        assertEquals("https://www.youtube.com/watch?v=45cYwDMibGo", songs[0].toSong().url)
        assertEquals("", songs[0].subtitle) // not the play count
    }

    @Test fun playlist() {
        val json = reply("playlist")
        val songs = InnerTube.parsePage(json).shelves.first { it.kind == ShelfKind.LIST }.items.filter { it.isSong }
        assertEquals(listOf("Queen", "The White Stripes", "Nirvana"), songs.map { it.toSong().artist })
        // the next songs come from the playlist's own token, not the page's other one, which brings suggestions
        val other = json.getJSONObject("contents").getJSONObject("twoColumnBrowseResultsRenderer").getJSONObject("secondaryContents")
            .getJSONObject("sectionListRenderer").getJSONArray("continuations").getJSONObject(0).getJSONObject("nextContinuationData").getString("continuation")
        assertNotNull(InnerTube.firstMore(json))
        assertNotEquals(other, InnerTube.firstMore(json))
        json.getJSONObject("contents").getJSONObject("twoColumnBrowseResultsRenderer").getJSONObject("secondaryContents")
            .getJSONObject("sectionListRenderer").getJSONArray("contents").getJSONObject(0).getJSONObject("musicPlaylistShelfRenderer").getJSONArray("contents").remove(3)
        assertEquals(null, InnerTube.firstMore(json)) // a short playlist has no more
    }

    @Test fun searchInAnotherLanguage() {
        val page = InnerTube.parseSearch(reply("search"))
        val top = page.shelves.first { it.title == "Top result" }.items.single()
        assertEquals("Shakira", top.toSong().artist)
        val songs = page.shelves.first { it.title == "Canción" }.items
        assertEquals("nOj6d-HOw2w", songs[0].videoId)
        assertEquals("Shakira", songs[0].toSong().artist)
        // even with the type word still in front, as on Home
        assertEquals("Shakira", songs[0].copy(subtitle = "Canción • Shakira").toSong().artist)
        assertTrue(page.shelves.flatMap { it.items }.any { it.round && it.title == "Shakira" })
    }

    @Test fun pagesGoOnUntilAnEmptyPart() {
        fun song(id: String) = """{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"$id"},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"$id"}]}}}]}}"""
        val token = """"continuations":[{"nextContinuationData":{"continuation":"t2"}}]"""
        val a = Item("a", "", null, "a", null, false)
        val page = Page("", "", null, listOf(Shelf("Songs", listOf(a), ShelfKind.LIST)), next = Next("search", "t1", "v"))
        val list = InnerTube.adding(JSONObject("""{"continuationContents":{"musicShelfContinuation":{"contents":[${song("b")}],$token}}}"""), page)
        assertEquals(listOf("a", "b"), list.shelves.single().items.map { it.videoId })
        assertEquals(Next("search", "t2", "v"), list.next)
        assertTrue(list.scroll === page.scroll)
        val home = InnerTube.adding(JSONObject("""{"continuationContents":{"sectionListContinuation":{"contents":[{"musicShelfRenderer":{"title":{"runs":[{"text":"New"}]},"contents":[${song("c")}]}}]}}}"""), page)
        assertEquals(listOf("Songs", "New"), home.shelves.map { it.title })
        assertEquals(null, home.next)
        assertEquals(null, InnerTube.adding(JSONObject("""{"continuationContents":{"musicShelfContinuation":{$token}}}"""), page).next)
    }

    @Test fun playErrorsInPlainWords() {
        assertEquals("This song is age-restricted on YouTube.", friendly("Sign in to confirm your age"))
        assertEquals("This song is age-restricted on YouTube.", friendly("This age-restricted video cannot be watched anonymously"))
        assertTrue("bot" in friendly("Sign in to confirm you’re not a bot"))
    }
}
