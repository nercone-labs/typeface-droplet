package dev.nercone.typefacedroplet.library

import android.content.Context
import android.graphics.Typeface
import android.net.Uri
import dev.nercone.typefacedroplet.config.DurableFile
import dev.nercone.typefacedroplet.engine.Engine
import dev.nercone.typefacedroplet.engine.EngineJson
import dev.nercone.typefacedroplet.engine.FaceInfo
import dev.nercone.typefacedroplet.engine.FontInfo
import dev.nercone.typefacedroplet.engine.FontSource
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.ListSerializer

/** A font file the user can choose. */
@Serializable
data class LibraryFont(
    /** The SHA-256 of the font bytes; the id of the font in configurations. */
    val id: String,
    val source: FontSource,
    val info: FontInfo,
    val origin: Origin,
    /** For a bundled font: its asset name under `fonts/`. For an imported font: the original file name. */
    val name: String,
) {
    enum class Origin { BUNDLED, IMPORTED }

    val face: FaceInfo? get() = info.faces.firstOrNull()

    /** The name shown to users: family and subfamily of the first face, which tells upright and italic apart. */
    val label: String
        get() = face?.let { face -> listOfNotNull(face.family, face.subfamily?.takeIf { it != "Regular" }).joinToString(" ") }?.ifEmpty { null } ?: name

    /** Whether the first face is italic. */
    val italic: Boolean get() = face?.italic == true
}

/**
 * The fonts available to the user: the fonts bundled in the APK and the fonts the user imported.
 *
 * Bundled fonts are stored uncompressed in the APK and referred to in place, as a range of the
 * APK file, so they are never copied. Imported fonts are copied into the files directory,
 * named after their SHA-256. The list, with the inspection results, is kept in `library.json`;
 * bundled fonts are inspected again only when the APK changes.
 */
class FontLibrary(val context: Context, val engine: Engine) {
    val mutex = Mutex()
    private val state = MutableStateFlow<List<LibraryFont>>(emptyList())
    val fonts: StateFlow<List<LibraryFont>> = state
    val directory = File(context.filesDir, DIRECTORY)
    val index = File(context.filesDir, INDEX)
    val serializer = ListSerializer(LibraryFont.serializer())
    val typefaces = ConcurrentHashMap<TypefaceKey, Typeface>()

    /** The face of a font a preview is drawn with. */
    data class TypefaceKey(val id: String, val weight: Int, val italic: Boolean)

    fun font(id: String): LibraryFont? = fonts.value.firstOrNull { it.id == id }

    fun bundled(name: String): LibraryFont? = fonts.value.firstOrNull { it.origin == LibraryFont.Origin.BUNDLED && it.name == name }

    /**
     * Loads the list and refreshes the bundled fonts if the APK changed. An imported font whose
     * entry is missing from the list (a list that could not be read or stored) is found again
     * from its file, which is named after its SHA-256. The list is stored again only when it
     * changed, not at every start.
     *
     * Returns the bundled fonts whose content changed since the list was stored (an update of the
     * application brought a new release of a font under the same asset name), as their earlier
     * id to their new id, so that the configuration and the settings can follow them: a font is
     * known by the SHA-256 of its bytes, which a new release changes. While there are any, the
     * list is not stored: the caller stores it with `store` once the configuration follows the
     * new ids, so that a process that dies in between finds the same renewals at its next start
     * instead of a stored list that no longer tells the earlier ids.
     */
    suspend fun load(): Map<String, String> = mutex.withLock {
        val stored = withContext(Dispatchers.IO) { readIndex() }
        val apk = context.applicationInfo.sourceDir
        val names = withContext(Dispatchers.IO) { context.assets.list(ASSET_DIRECTORY).orEmpty() }
            .filter { name -> EXTENSIONS.any { name.endsWith(".$it", ignoreCase = true) } }
            .sorted()
        val bundled = names.mapNotNull { name ->
            val source = withContext(Dispatchers.IO) {
                context.assets.openFd("$ASSET_DIRECTORY/$name").use { descriptor -> FontSource(apk, descriptor.startOffset, descriptor.length) }
            }
            stored.orEmpty().firstOrNull { it.origin == LibraryFont.Origin.BUNDLED && it.name == name && it.source == source }
                ?: inspectBundled(source, name)
        }
        val imported = withContext(Dispatchers.IO) { stored.orEmpty().filter { it.origin == LibraryFont.Origin.IMPORTED && File(it.source.path).isFile } }
        val recovered = recover((bundled + imported).map { it.id }.toSet())
        val list = (bundled + imported + recovered).sortedWith(ORDER)
        val renewals = renewals(stored.orEmpty(), bundled)
        if (list == stored || renewals.isNotEmpty()) state.value = list else publish(list)
        renewals
    }

    /** Stores the list as it is, which `load` leaves unstored while bundled fonts were renewed. */
    suspend fun store() = mutex.withLock { publish(fonts.value) }

    /** The stored list, or `null` when there is none or it cannot be read. */
    fun readIndex(): List<LibraryFont>? = try {
        EngineJson.json.decodeFromString(serializer, index.readText())
    } catch (error: IOException) {
        null
    } catch (error: SerializationException) {
        null
    } catch (error: IllegalArgumentException) {
        null
    }

    /**
     * The imported fonts in the directory that `listed` lacks, inspected again; their original
     * file names are lost, so they are named after their file. A file whose content no longer has
     * the SHA-256 it is named after is damaged and can never be used (the engine checks it), so it
     * is deleted; a file the engine cannot read now stays for the next load. A temporary copy left
     * by an import that was interrupted is deleted.
     */
    suspend fun recover(listed: Set<String>): List<LibraryFont> {
        val files = withContext(Dispatchers.IO) {
            File(directory, TEMPORARY).delete()
            directory.listFiles().orEmpty().filter { file -> FILE_NAME.matches(file.name) && file.name.substringBefore('.') !in listed }
        }
        return files.mapNotNull { file ->
            val id = file.name.substringBefore('.')
            val source = FontSource(file.absolutePath)
            try {
                if (engine.hash(source).value.sha256 != id) {
                    withContext(Dispatchers.IO) { file.delete() }
                    null
                } else {
                    LibraryFont(id, source, engine.inspect(source).value, LibraryFont.Origin.IMPORTED, file.name)
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                null
            }
        }
    }

    /**
     * A bundled font inspected by the engine, or `null` if the engine cannot read it: such a font
     * is left out of the library rather than making the whole library fail to load.
     */
    suspend fun inspectBundled(source: FontSource, name: String): LibraryFont? = try {
        val id = engine.hash(source).value.sha256
        LibraryFont(id, source, engine.inspect(source).value, LibraryFont.Origin.BUNDLED, name)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        null
    }

    /**
     * Copies a font chosen by the user into the library. Throws if it is not a font the engine
     * can read; nothing of it is kept then.
     */
    suspend fun import(uri: Uri, displayName: String): LibraryFont = mutex.withLock {
        withContext(Dispatchers.IO) { directory.mkdirs() }
        val temporary = File(directory, TEMPORARY)
        try {
            importLocked(uri, displayName, temporary)
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { temporary.delete() }
        }
    }

    private suspend fun importLocked(uri: Uri, displayName: String, temporary: File): LibraryFont {
        val id = withContext(Dispatchers.IO) {
            val digest = MessageDigest.getInstance("SHA-256")
            val input = context.contentResolver.openInputStream(uri) ?: throw IllegalArgumentException("cannot open $uri")
            input.use { stream ->
                FileOutputStream(temporary).use { output ->
                    val buffer = ByteArray(BUFFER_SIZE)
                    while (true) {
                        val read = stream.read(buffer)
                        if (read < 0) break
                        digest.update(buffer, 0, read)
                        output.write(buffer, 0, read)
                    }
                    // On the storage before it is kept under its name: the list, written
                    // durably, must never name an empty file after a power loss.
                    output.fd.sync()
                }
            }
            digest.digest().joinToString("") { "%02x".format(it) }
        }
        fonts.value.firstOrNull { it.id == id }?.let { return it }
        val info = engine.inspect(FontSource(temporary.absolutePath)).value
        // The format names the file, so it must be one of the formats a name may have.
        if (info.format !in EXTENSIONS) throw IOException("unexpected font format ${info.format}")
        val file = File(directory, "$id.${info.format}")
        withContext(Dispatchers.IO) {
            if (!temporary.renameTo(file)) throw IOException("cannot store $file")
        }
        val font = LibraryFont(id, FontSource(file.absolutePath), info, LibraryFont.Origin.IMPORTED, displayName)
        publish(fonts.value + font)
        return font
    }

    /**
     * Removes an imported font. Bundled fonts cannot be removed. The list is stored without it
     * before its file is deleted, and a file that cannot be deleted is an error: `load` would find
     * the font again from its file.
     */
    suspend fun remove(id: String) = mutex.withLock {
        val font = fonts.value.firstOrNull { it.id == id && it.origin == LibraryFont.Origin.IMPORTED } ?: return@withLock
        typefaces.keys.removeAll { it.id == id }
        publish(fonts.value - font)
        withContext(Dispatchers.IO) {
            val file = File(font.source.path)
            if (!file.delete() && file.exists()) throw IOException("cannot delete $file")
        }
    }

    /**
     * Makes `list` the library and stores it. The list is published even when it cannot be
     * stored: the fonts exist, and the next load finds the bundled ones again, and the imported
     * ones from their files (`recover`).
     */
    suspend fun publish(list: List<LibraryFont>) {
        val sorted = list.sortedWith(ORDER)
        state.value = sorted
        withContext(Dispatchers.IO) { DurableFile.write(index, EngineJson.json.encodeToString(serializer, sorted)) }
    }

    /**
     * A typeface for previews: the first face at `weight`, with the `wght` axis set when the face
     * has one. Typefaces are cached, as fonts with large character sets take a while to load.
     */
    fun typeface(font: LibraryFont, weight: Int = 400, italic: Boolean = font.italic): Typeface? {
        val key = TypefaceKey(font.id, weight, italic)
        typefaces[key]?.let { return it }
        val typeface = runCatching {
            val builder = when (font.origin) {
                LibraryFont.Origin.BUNDLED -> Typeface.Builder(context.assets, "$ASSET_DIRECTORY/${font.name}")
                LibraryFont.Origin.IMPORTED -> Typeface.Builder(File(font.source.path))
            }
            builder.setTtcIndex(0).setWeight(weight).setItalic(italic)
            font.face?.weightAxis?.let { axis -> builder.setFontVariationSettings("'wght' ${weight.toFloat().coerceIn(axis.minimum, axis.maximum)}") }
            builder.build()
        }.getOrNull() ?: return null
        typefaces[key] = typeface
        return typeface
    }

    companion object {
        /**
         * The bundled fonts of `current` that `stored` has under the same asset name with another
         * id: earlier id to current id. Imported fonts never change their id.
         */
        fun renewals(stored: List<LibraryFont>, current: List<LibraryFont>): Map<String, String> {
            val earlier = stored.filter { it.origin == LibraryFont.Origin.BUNDLED }.associate { it.name to it.id }
            return current
                .filter { it.origin == LibraryFont.Origin.BUNDLED }
                .mapNotNull { font -> earlier[font.name]?.takeIf { it != font.id }?.let { it to font.id } }
                .toMap()
        }

        const val ASSET_DIRECTORY = "fonts"
        const val DIRECTORY = "fonts"
        const val INDEX = "library.json"

        /** The copy of a font being imported, in `DIRECTORY`. */
        const val TEMPORARY = ".import.tmp"
        const val BUFFER_SIZE = 256 * 1024
        val EXTENSIONS = listOf("ttf", "otf", "ttc")

        /** The name of an imported font file: its SHA-256 and its format. */
        val FILE_NAME = Regex("[0-9a-f]{64}\\.(ttf|otf|ttc)")

        /** Bundled fonts first, then by family, upright before italic, then by name. */
        val ORDER: Comparator<LibraryFont> = compareBy<LibraryFont> { it.origin }
            .thenBy { it.face?.family.orEmpty() }
            .thenBy { it.italic }
            .thenBy { it.name }
    }
}
