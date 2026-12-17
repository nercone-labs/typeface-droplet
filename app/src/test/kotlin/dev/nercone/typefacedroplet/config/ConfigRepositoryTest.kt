package dev.nercone.typefacedroplet.config

import dev.nercone.typefacedroplet.engine.Config
import dev.nercone.typefacedroplet.engine.FontEntry
import dev.nercone.typefacedroplet.engine.FontSource
import dev.nercone.typefacedroplet.engine.FontInfo
import dev.nercone.typefacedroplet.library.LibraryFont
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The stored configurations: which documents this version may use, the family names written into
 * fonts (only those the user wrote, so that the engine names the other copies), and the fonts of
 * a configuration against the library.
 */
class ConfigRepositoryTest {
    fun font(id: String, path: String) = LibraryFont(id, FontSource(path), FontInfo("ttf", 1, emptyList()), LibraryFont.Origin.IMPORTED, "$id.ttf")

    @Test
    fun aConfigurationOfThisVersionIsRead() {
        val config = ConfigRepository.decode("""{"version":${Config.VERSION},"guardSeconds":30}""")
        assertEquals(Config(guardSeconds = 30), config)
        // A configuration that names no version is of the first one, as the engine reads it.
        assertEquals(Config(), ConfigRepository.decode("{}"))
    }

    @Test
    fun aConfigurationOfAnotherVersionIsNotUsed() {
        // Its fields this version does not know would be dropped when it is written again.
        assertNull(ConfigRepository.decode("""{"version":${Config.VERSION + 1},"guardSeconds":30,"future":true}"""))
        assertNull(ConfigRepository.decode("""{"version":0}"""))
    }

    @Test
    fun aDocumentThatIsNotAConfigurationIsNotUsed() {
        assertNull(ConfigRepository.decode(""))
        assertNull(ConfigRepository.decode("{"))
        assertNull(ConfigRepository.decode("[]"))
        assertNull(ConfigRepository.decode("""{"guardSeconds":"long"}"""))
        assertNull(ConfigRepository.decode("""{"rules":[{"match":{"color":"red"},"replace":"sans"}]}"""))
    }

    @Test
    fun synchronizingMakesTheFontsThoseOfTheLibrary() {
        val config = Config(fonts = listOf(entry("a", "Mine"), entry("gone")))
        val synchronized = ConfigRepository.synchronize(config, listOf(font("a", "/new/a.ttf"), font("b", "/new/b.ttf")))
        assertEquals(listOf(FontEntry("a", FontSource("/new/a.ttf"), rename = "Mine"), FontEntry("b", FontSource("/new/b.ttf"))), synchronized.fonts)
    }

    @Test
    fun relocatingMovesTheFontsTheLibraryHasAndKeepsTheOthers() {
        // The engine uses the copy it installed of a font the library lost, found by its id.
        val config = Config(fonts = listOf(entry("a", "Mine"), entry("gone")))
        val relocated = ConfigRepository.relocate(config, listOf(font("a", "/new/a.ttf"), font("b", "/new/b.ttf")))
        assertEquals(listOf(FontEntry("a", FontSource("/new/a.ttf"), rename = "Mine"), entry("gone")), relocated.fonts)
        assertEquals(config.copy(fonts = relocated.fonts), relocated)
    }
    fun entry(id: String, rename: String? = null) = FontEntry(id, FontSource("/fonts/$id.ttf"), rename = rename)

    @Test
    fun fontsKeepOnlyTheNamesTheUserWrote() {
        val config = Config(fonts = listOf(entry("a", "Roboto"), entry("b", "Noto Serif"), entry("c", "Droid Sans Mono"), entry("d", "Kept"), entry("e"), entry("f", "Old")))
        val named = ConfigRepository.name(config, mapOf("b" to "Noto Serif", "e" to "Mine", "f" to "New"))
        val renames = named.fonts.associate { it.id to it.rename }
        assertEquals(
            mapOf("a" to null, "b" to "Noto Serif", "c" to null, "d" to "Kept", "e" to "Mine", "f" to "New"),
            renames,
        )
        assertEquals(config.copy(fonts = named.fonts), named)
    }
}
