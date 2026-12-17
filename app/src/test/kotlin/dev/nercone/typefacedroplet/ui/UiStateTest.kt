package dev.nercone.typefacedroplet.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the frame tells is running: an operation on the system first, an import otherwise. */
class UiStateTest {
    @Test
    fun nothingRunsByDefault() {
        assertNull(UiState().activity)
    }

    @Test
    fun anImportIsToldWhenNoOperationRuns() {
        assertEquals(Operation.IMPORTING, UiState(imports = 1).activity)
        assertEquals(Operation.IMPORTING, UiState(imports = 2).activity)
    }

    @Test
    fun anOperationIsToldBeforeAnImport() {
        assertEquals(Operation.APPLYING, UiState(operation = Operation.APPLYING, imports = 1).activity)
        assertEquals(Operation.CHECKING, UiState(operation = Operation.CHECKING).activity)
    }
}
