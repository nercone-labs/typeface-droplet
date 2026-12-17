package dev.nercone.typefacedroplet.ui

import androidx.compose.runtime.saveable.Saver
import dev.nercone.typefacedroplet.engine.EngineJson
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationException

/** Savers for `rememberSaveable`, so that what the user is editing survives a rotation or the end of the process. */
object Savers {
    /**
     * Saves a value as its JSON text, for values a saved state cannot hold as they are (lists of
     * faces, maps of axes). A text that cannot be read back restores nothing, and the value is
     * made again as at first.
     */
    fun <T> json(serializer: KSerializer<T>): Saver<T, String> = Saver(
        save = { value -> EngineJson.json.encodeToString(serializer, value) },
        restore = { text ->
            try {
                EngineJson.json.decodeFromString(serializer, text)
            } catch (error: SerializationException) {
                null
            } catch (error: IllegalArgumentException) {
                null
            }
        },
    )
}
