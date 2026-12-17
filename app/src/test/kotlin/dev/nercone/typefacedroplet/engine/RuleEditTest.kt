package dev.nercone.typefacedroplet.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

/**
 * Rules are edited by their value, so that an edit made from a list read before another edit
 * changes the rule the user chose, or nothing, never another rule.
 */
class RuleEditTest {
    private val a = Rule(Matcher.Family("a"), Action.Replace("sans"))
    private val b = Rule(Matcher.Family("b"), Action.Replace("serif"))
    private val c = Rule(Matcher.File("c*"), Action.Replace("mono"))
    private val config = Config(rules = listOf(a, b, c))

    @Test
    fun aRuleIsReplacedInItsPlace() {
        assertEquals(listOf(a, c, c), config.replaceRule(b, c).rules)
    }

    @Test
    fun aRuleThatIsNoLongerThereChangesNothing() {
        val gone = Rule(Matcher.Language("ja"), Action.Replace("sans"))
        assertSame(config, config.replaceRule(gone, a))
        assertSame(config, config.deleteRule(gone))
        assertSame(config, config.moveRule(gone, 1))
    }

    @Test
    fun aRuleFoundElsewhereIsStillTheOneEdited() {
        val moved = config.copy(rules = listOf(c, a, b))
        assertEquals(listOf(c, a, a), moved.replaceRule(b, a).rules)
        assertEquals(listOf(c, b), moved.deleteRule(a).rules)
    }

    @Test
    fun ofIdenticalRulesTheFirstIsEdited() {
        val twice = Config(rules = listOf(a, b, a))
        assertEquals(listOf(b, a), twice.deleteRule(a).rules)
        assertEquals(listOf(c, b, a), twice.replaceRule(a, c).rules)
    }

    @Test
    fun aRuleMovesByOnePlaceAndNotPastTheEnds() {
        assertEquals(listOf(b, a, c), config.moveRule(b, -1).rules)
        assertEquals(listOf(a, c, b), config.moveRule(b, 1).rules)
        assertSame(config, config.moveRule(a, -1))
        assertSame(config, config.moveRule(c, 1))
    }
}
