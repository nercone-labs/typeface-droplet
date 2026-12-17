package dev.nercone.typefacedroplet.config

import android.content.Context
import dev.nercone.typefacedroplet.engine.Config
import dev.nercone.typefacedroplet.engine.EngineJson
import dev.nercone.typefacedroplet.engine.FontEntry
import dev.nercone.typefacedroplet.library.LibraryFont
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerializationException

/**
 * The configurations of the application, in the format of the engine: the one the user edits
 * (`config.json`), and a copy of the one the engine applied last (`applied-config.json`), which
 * the application applies again after a boot.
 *
 * `fonts` of the edited configuration always lists every font of the library (keeping the family
 * name the user set for each), so that roles may refer to any of them; the engine only installs
 * the fonts that the rules actually use.
 */
class ConfigRepository(context: Context) {
    val file = File(context.filesDir, FILE)
    val appliedFile = File(context.filesDir, APPLIED_FILE)
    private val state = MutableStateFlow<Config?>(null)
    val config: StateFlow<Config?> = state
    val mutex = Mutex()

    /** The file an unreadable configuration was moved to by `load`, until `takeSetAside` takes it. */
    @Volatile
    private var setAside: File? = null

    /** The file an unreadable configuration was moved to since this was last called, if any. */
    fun takeSetAside(): File? = setAside.also { setAside = null }

    /**
     * Reads the stored configuration, or `null` when there is none. A file that cannot be
     * decoded (damaged, or written by a version of another format) is moved aside, to a name of
     * its own (`setAside`), rather than overwritten, so that the rules the user wrote are not lost
     * when a new configuration is made. A failure to read the file at all (`IOException`) is
     * thrown: the file may be fine, and must not be replaced.
     */
    suspend fun load(): Config? = mutex.withLock {
        val loaded = withContext(Dispatchers.IO) {
            if (!file.exists()) return@withContext null
            decode(file.readText()) ?: moveAside()
        }
        state.value = loaded
        loaded
    }

    /** Moves the unreadable file aside; throws when it cannot, so that nothing replaces it. */
    private fun moveAside(): Config? {
        val target = File(file.parentFile, "$FILE.${System.currentTimeMillis()}$UNREADABLE_SUFFIX")
        if (!file.renameTo(target)) throw IOException("cannot move the unreadable $file aside")
        setAside = target
        return null
    }

    suspend fun save(next: Config) = mutex.withLock { write(next) }

    /** Replaces the configuration with `transform` of the current one, if there is one. */
    suspend fun update(transform: suspend (Config) -> Config) = mutex.withLock {
        state.value?.let { current ->
            val next = transform(current)
            if (next != current) write(next)
        }
    }

    /** Writes `next` whole (to a temporary file that replaces the old one), then publishes it. */
    private suspend fun write(next: Config) {
        withContext(Dispatchers.IO) { DurableFile.write(file, EngineJson.json.encodeToString(Config.serializer(), next)) }
        state.value = next
    }

    /**
     * The configuration the engine applied last, as it was handed to the engine, or `null` when
     * there is none (nothing was applied since a version that keeps it) or it cannot be read.
     */
    suspend fun loadApplied(): Config? = withContext(Dispatchers.IO) {
        try {
            decode(appliedFile.readText())
        } catch (error: IOException) {
            null
        }
    }

    /** Keeps `applied`, which the engine has just applied, for `loadApplied`. */
    suspend fun saveApplied(applied: Config) = withContext(Dispatchers.IO) {
        DurableFile.write(appliedFile, EngineJson.json.encodeToString(Config.serializer(), applied))
    }

    companion object {
        const val FILE = "config.json"
        const val APPLIED_FILE = "applied-config.json"
        const val UNREADABLE_SUFFIX = ".unreadable"

        /**
         * The family names that earlier versions wrote into the fonts of the roles sans, serif and
         * mono when the user named none. The engine now names each copy of a font after the family
         * it replaces (Roboto, Google Sans, Noto Serif, ...), which a fixed name would prevent.
         */
        val FORMER_DEFAULT_NAMES = setOf("Roboto", "Noto Serif", "Droid Sans Mono")

        /**
         * The configuration `text` holds, or `null` when it is not one this version can use: it
         * cannot be decoded, or it says a version of the format other than `Config.VERSION`. A
         * configuration of another version is not decoded as this one: its fields this version
         * does not know would be dropped when it is written again.
         */
        fun decode(text: String): Config? {
            val config = try {
                EngineJson.json.decodeFromString(Config.serializer(), text)
            } catch (error: SerializationException) {
                return null
            } catch (error: IllegalArgumentException) {
                return null
            }
            return config.takeIf { it.supported }
        }

        /**
         * Gives every font the family name the user wrote (`names`). A name the configuration has
         * from an earlier version stays, unless it is one of the former default names.
         */
        fun name(config: Config, names: Map<String, String>): Config =
            config.copy(fonts = config.fonts.map { entry -> entry.copy(rename = names[entry.id] ?: entry.rename?.takeUnless { it in FORMER_DEFAULT_NAMES }) })

        /** Makes `fonts` match the library: new fonts are added, removed fonts dropped, moved fonts updated. */
        fun synchronize(config: Config, library: List<LibraryFont>): Config {
            val known = config.fonts.associateBy { it.id }
            val fonts = library.map { font -> known[font.id]?.copy(source = font.source) ?: FontEntry(font.id, font.source) }
            return config.copy(fonts = fonts)
        }

        /**
         * Points the fonts of `config` at where the library has them now (an update of the
         * application moves the bundled fonts), for the engine. A font the library no longer has
         * keeps its entry: the engine uses the copy it installed (it is found by id, without the
         * source), and the configuration applied before a font was removed is still whole.
         */
        fun relocate(config: Config, library: List<LibraryFont>): Config {
            val sources = library.associate { it.id to it.source }
            return config.copy(fonts = config.fonts.map { entry -> sources[entry.id]?.let { entry.copy(source = it) } ?: entry })
        }
    }
}
