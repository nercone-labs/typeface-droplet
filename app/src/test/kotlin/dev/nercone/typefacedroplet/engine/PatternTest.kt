package dev.nercone.typefacedroplet.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The wildcard patterns of rules, as the engine defines them (crates/typeface-droplet/src/pattern.rs):
 * case-sensitive, `*` matches any sequence of characters including none, `?` exactly one
 * character, and every other character only itself.
 */
class PatternTest {
    private fun matches(pattern: String, name: String) = Pattern(pattern).matches(name)

    @Test
    fun aPatternWithoutWildcardsMatchesOnlyItself() {
        assertTrue(matches("sans-serif", "sans-serif"))
        assertFalse(matches("sans-serif", "sans-serif-condensed"))
        assertFalse(matches("sans-serif", "sans"))
        assertTrue(matches("", ""))
        assertFalse(matches("", "a"))
    }

    @Test
    fun matchingIsCaseSensitive() {
        assertFalse(matches("roboto", "Roboto"))
        assertFalse(matches("Roboto*", "roboto-Regular"))
    }

    @Test
    fun aStarMatchesAnySequenceIncludingNone() {
        assertTrue(matches("google-sans*", "google-sans"))
        assertTrue(matches("google-sans*", "google-sans-text"))
        assertTrue(matches("*", ""))
        assertTrue(matches("*", "anything"))
        assertTrue(matches("a*b*c", "abc"))
        assertTrue(matches("a*b*c", "aXXbYYc"))
        assertFalse(matches("a*b*c", "aXXbYY"))
        assertTrue(matches("**", "x"))
        assertTrue(matches("*-Regular", "Roboto-Regular"))
    }

    @Test
    fun aQuestionMarkMatchesExactlyOneCharacter() {
        assertTrue(matches("Noto?", "NotoX"))
        assertFalse(matches("Noto?", "Noto"))
        assertFalse(matches("Noto?", "NotoXY"))
        assertTrue(matches("?*", "a"))
        assertFalse(matches("?*", ""))
    }

    @Test
    fun otherCharactersAreLiteralEvenWhereARegularExpressionWouldNotBe() {
        assertTrue(matches("a.b", "a.b"))
        assertFalse(matches("a.b", "axb"))
        assertTrue(matches("(x)+[y]", "(x)+[y]"))
        assertFalse(matches("x+", "xx"))
        assertTrue(matches("\\d", "\\d"))
    }

    @Test
    fun aPatternThatWouldBacktrackExponentiallyIsMatchedPromptly() {
        val name = "a".repeat(5_000)
        val pattern = "*a".repeat(40) + "b"
        val started = System.nanoTime()
        assertFalse(matches(pattern, name))
        val seconds = (System.nanoTime() - started) / 1e9
        assertTrue("took $seconds s", seconds < 5)
    }

    @Test
    fun theStemOfAFileDropsOnlyAFontExtension() {
        assertEquals("Roboto-Regular", FamilyInfo.stem("Roboto-Regular.ttf"))
        assertEquals("NotoSansCJK-Regular", FamilyInfo.stem("NotoSansCJK-Regular.TTC"))
        assertEquals("Font", FamilyInfo.stem("Font.Otf"))
        assertEquals("Font.woff2", FamilyInfo.stem("Font.woff2"))
        assertEquals("Font", FamilyInfo.stem("Font"))
        assertEquals("Font.ttf", FamilyInfo.stem("Font.ttf.ttf"))
    }

    @Test
    fun aQuestionMarkMatchesOneCharacterOutsideTheBasicPlane() {
        // `?` is one character, as the engine reads it, also where UTF-16 needs two units.
        assertTrue(matches("Emoji ?", "Emoji \uD83D\uDE00"))
        assertFalse(matches("Emoji ??", "Emoji \uD83D\uDE00"))
    }
}
