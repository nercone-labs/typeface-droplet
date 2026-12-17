package dev.nercone.typefacedroplet.library

import dev.nercone.typefacedroplet.engine.Config
import dev.nercone.typefacedroplet.engine.Face
import dev.nercone.typefacedroplet.engine.FaceInfo
import dev.nercone.typefacedroplet.engine.FaceStyle
import dev.nercone.typefacedroplet.engine.FontEntry
import dev.nercone.typefacedroplet.engine.FontInfo
import dev.nercone.typefacedroplet.engine.FontSource
import dev.nercone.typefacedroplet.engine.Role
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A font is known by the SHA-256 of its bytes. When an update of the application brings a new
 * release of a bundled font under the same asset name, its id changes, and everything that named
 * the earlier id must name the new one.
 */
class RenewalTest {
    fun font(id: String, name: String, origin: LibraryFont.Origin = LibraryFont.Origin.BUNDLED) = LibraryFont(
        id = id,
        source = FontSource("/data/app/base.apk", 100, 2000),
        info = FontInfo("ttf", 1, listOf(FaceInfo(0, "Family", "Regular", null, null, 400, false, "truetype", emptyList(), 0))),
        origin = origin,
        name = name,
    )

    @Test
    fun aBundledFontWithNewContentIsRenewed() {
        val stored = listOf(font("old-sans", "Sans.ttf"), font("same-serif", "Serif.ttf"))
        val current = listOf(font("new-sans", "Sans.ttf"), font("same-serif", "Serif.ttf"))
        assertEquals(mapOf("old-sans" to "new-sans"), FontLibrary.renewals(stored, current))
    }

    @Test
    fun importedFontsAndNewAssetsAreNotRenewals() {
        val stored = listOf(font("imported", "Sans.ttf", LibraryFont.Origin.IMPORTED))
        val current = listOf(font("new-sans", "Sans.ttf"), font("new-mono", "Mono.ttf"))
        assertEquals(emptyMap<String, String>(), FontLibrary.renewals(stored, current))
        assertEquals(emptyMap<String, String>(), FontLibrary.renewals(emptyList(), current))
    }

    @Test
    fun aConfigurationFollowsRenewedFonts() {
        val config = Config(
            fonts = listOf(FontEntry("old", FontSource("/old.apk", 1, 2), rename = "Mine"), FontEntry("other", FontSource("/other.ttf"))),
            roles = listOf(Role("sans", listOf(Face("old", FaceStyle.NORMAL, 300), Face("other")))),
        )
        val renewed = config.replaceFonts(mapOf("old" to "new"))
        assertEquals(listOf("new", "other"), renewed.fonts.map { it.id })
        assertEquals("Mine", renewed.font("new")?.rename)
        assertEquals(listOf(Face("new", FaceStyle.NORMAL, 300), Face("other")), renewed.role("sans")?.faces)
    }

    @Test
    fun aRenewedIdAlreadyListedIsListedOnce() {
        val config = Config(fonts = listOf(FontEntry("old", FontSource("/a")), FontEntry("new", FontSource("/b"))))
        assertEquals(listOf("new"), config.replaceFonts(mapOf("old" to "new")).fonts.map { it.id })
    }

    @Test
    fun noRenewalChangesNothing() {
        val config = Config(fonts = listOf(FontEntry("a", FontSource("/a"))))
        assertEquals(config, config.replaceFonts(emptyMap()))
    }
}
