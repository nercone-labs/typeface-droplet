package dev.nercone.typefacedroplet.ui

import androidx.compose.runtime.saveable.SaverScope
import dev.nercone.typefacedroplet.engine.Face
import dev.nercone.typefacedroplet.engine.FaceStyle
import kotlinx.serialization.builtins.ListSerializer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What is being edited is restored as it was saved, and a saved text that cannot be read restores nothing. */
class SaversTest {
    private val scope = object : SaverScope {
        override fun canBeSaved(value: Any): Boolean = true
    }
    private val saver = Savers.json(ListSerializer(Face.serializer()))

    @Test
    fun aValueIsRestoredAsItWasSaved() {
        val faces = listOf(Face("a".repeat(64), FaceStyle.ITALIC, 700, mapOf("opsz" to 14f)), Face("b".repeat(64)))
        val saved = with(saver) { scope.save(faces) }!!
        assertEquals(faces, saver.restore(saved))
    }

    @Test
    fun aTextThatCannotBeReadRestoresNothing() {
        assertNull(saver.restore("not json"))
        assertNull(saver.restore("""[{"style":"italic"}]"""))
    }
}
