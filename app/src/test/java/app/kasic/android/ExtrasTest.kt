package app.kasic.android

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class ExtrasTest {
    @Test fun eachLineGetsItsOwn() {
        assertEquals(listOf("kimi", ""), Extras.readLatin("""{"lines":[{"text":"kimi","marks":[[3,4]]},{"text":"","marks":[]}]}""", 2))
        assertNull(Extras.readLatin("""{"lines":[{"text":"kimi"}]}""", 2))
        assertNull(Extras.readLatin("""{"error":"x"}""", 1))
        assertEquals(listOf("You", "", ""), Extras.meanings(JSONObject("""{"lines":[{"translation":" You "},{"translation":null},{"translation":"Oh"}]}"""), listOf("君", "a", "oh")))
        assertNull(Extras.meanings(JSONObject("""{"lines":[]}"""), listOf("君")))
        assertEquals(listOf("You there", "me"), Extras.cut(JSONArray("""[[["You  ","君"],["there\nme","x"],[null,null,"y"]],null,"ja"]"""), 2))
        assertNull(Extras.cut(JSONArray("""[[["one line","x"]]]"""), 2))
    }

    @Test fun lettersAndLanguages() {
        assertTrue(Extras.foreign("Oh 君") && Extras.foreign("같이") && Extras.foreign("Привет"))
        assertFalse(Extras.foreign("Café, naïve ♪ 123 “yes”"))
        assertEquals(listOf("id", "zh-TW", "zh-CN", "en"), listOf("id-ID", "zh-Hant-HK", "zh-CN", "en-GB").map { Extras.language(Locale.forLanguageTag(it)) })
        assertEquals("id", Extras.language(Locale("in", "ID")))
        assertEquals("日曜", Lyrics.realKanji("\u2F47曜"))
    }
}
