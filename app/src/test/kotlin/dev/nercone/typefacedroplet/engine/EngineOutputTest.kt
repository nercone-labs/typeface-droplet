package dev.nercone.typefacedroplet.engine

import dev.nercone.typefacedroplet.library.LibraryFont
import dev.nercone.typefacedroplet.privilege.CommandResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The application reads what the engine prints. The fixtures in `resources/engine` were printed
 * by the engine itself (`typeface-droplet state`, `library import`), so that a change of either
 * side that breaks the other fails here.
 */
class EngineOutputTest {
    private fun fixture(name: String): CommandResult =
        CommandResult(0, checkNotNull(javaClass.getResource("/engine/$name")) { name }.readText(), "")

    @Test
    fun theStateIsReadWhole() {
        val state = EngineProtocol.read(EngineJson.json, fixture("state.json"), StateReport.serializer()).value
        assertEquals(Config.VERSION, state.engine.configVersion)
        assertFalse(state.status.applied)
        assertEquals(null, state.status.hook.service)
        assertTrue(state.workspace.config.supported)
        assertFalse(state.workspace.pending)
        assertTrue(state.workspace.settings.bootHook)
    }

    @Test
    fun anImportTellsTheFontAndTheWorkspace() {
        val imported = EngineProtocol.read(EngineJson.json, fixture("import.json"), ImportReport.serializer()).value
        assertEquals(LibraryFont.Origin.IMPORTED, imported.font.origin)
        assertEquals(64, imported.font.id.length)
        assertEquals("ttf", imported.font.extension)
        assertFalse(imported.known)
        assertTrue(imported.workspace.fonts.any { it.id == imported.font.id })
    }

    @Test
    fun outcomesAfterABootUseTheOutcomeDiscriminator() {
        val json = EngineJson.json
        for ((text, expected) in listOf(
            """{"outcome": "alreadyApplied"}""" to AfterBootReport.AlreadyApplied,
            """{"outcome": "nothingSaved"}""" to AfterBootReport.NothingSaved,
            """{"outcome": "disabled"}""" to AfterBootReport.Disabled,
        )) {
            assertEquals(expected, json.decodeFromString(AfterBootReport.serializer(), text))
            assertEquals(expected, json.decodeFromString(AfterBootReport.serializer(), json.encodeToString(AfterBootReport.serializer(), expected)))
        }
        val applied = """{"outcome": "applied", "report": {"generation": 3, "documents": {}, "fonts": [], "reload": "served", "restarted": []}}"""
        val report = json.decodeFromString(AfterBootReport.serializer(), applied) as AfterBootReport.Applied
        assertEquals(ReloadOutcome.SERVED, report.report.reload)
    }
}
