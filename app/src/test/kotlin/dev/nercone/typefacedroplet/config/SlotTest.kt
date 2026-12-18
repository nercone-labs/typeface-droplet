package dev.nercone.typefacedroplet.config

import dev.nercone.typefacedroplet.engine.FaceStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The slots are named as `typeface-droplet select` and `WorkspaceReport.selection` name them. */
class SlotTest {
    @Test
    fun slotsAreNamedByCategoryAndStyle() {
        assertEquals(listOf("sans", "sans-italic", "serif", "serif-italic", "mono", "mono-italic"), Slot.ALL.map { it.argument })
        for (slot in Slot.ALL) assertEquals(slot, Slot.of(slot.argument))
        for (name in listOf("", "Sans", "sans-", "bold", "mono-italic-italic")) assertNull(name, Slot.of(name))
    }

    @Test
    fun aReportedSelectionKeepsTheSlotsThisVersionKnows() {
        val selection = Selection.of(mapOf("serif-italic" to "a", "display" to "b"))
        assertEquals(mapOf(Slot(Category.SERIF, FaceStyle.ITALIC) to "a"), selection.fonts)
    }
}
