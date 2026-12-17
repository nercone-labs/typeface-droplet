package dev.nercone.typefacedroplet.engine

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Which families of the system a rule matches, as the engine decides it
 * (`Generator::matches` in crates/typeface-droplet/src/generator.rs): a family rule by the name of
 * a named family that has fonts, a file rule by the stem of a font file of a named family, and a
 * language rule never a named family.
 */
class MatcherTest {
    private fun family(name: String?, vararg files: String) = FamilyInfo(kind = "fonts", element = "family", name = name, files = files.toList())

    @Test
    fun aFamilyRuleMatchesTheNameOfAFamilyWithFonts() {
        assertTrue(Matcher.Family("sans-serif").matches(family("sans-serif", "Roboto-Regular.ttf")))
        assertTrue(Matcher.Family("google-sans*").matches(family("google-sans-text", "GoogleSansText-Regular.ttf")))
        assertFalse(Matcher.Family("sans-serif").matches(family("serif", "NotoSerif-Regular.ttf")))
    }

    @Test
    fun aFamilyRuleDoesNotMatchAFamilyWithoutFonts() {
        assertFalse(Matcher.Family("sans-serif").matches(family("sans-serif")))
    }

    @Test
    fun aFileRuleMatchesTheStemOfAFontFile() {
        assertTrue(Matcher.File("Roboto-*").matches(family("sans-serif", "Roboto-Regular.ttf")))
        assertTrue(Matcher.File("Roboto-Regular").matches(family("sans-serif", "NotoSans.ttf", "Roboto-Regular.TTF")))
        assertFalse(Matcher.File("Roboto-Regular.ttf").matches(family("sans-serif", "Roboto-Regular.ttf")))
        assertFalse(Matcher.File("Roboto-*").matches(family("serif", "NotoSerif-Regular.ttf")))
    }

    @Test
    fun nothingMatchesAnUnnamedFamily() {
        val fallback = family(null, "NotoSansJP-Regular.otf")
        assertFalse(Matcher.Family("*").matches(fallback))
        assertFalse(Matcher.File("*").matches(fallback))
        assertFalse(Matcher.Language("*").matches(fallback))
    }

    @Test
    fun aLanguageRuleNeverMatchesANamedFamily() {
        assertFalse(Matcher.Language("*").matches(family("sans-serif", "Roboto-Regular.ttf")))
    }
}
