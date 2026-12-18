package dev.nercone.typefacedroplet.library

import android.content.Context
import android.graphics.Typeface
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Typefaces of the library for previews.
 *
 * The engine keeps the fonts in its store, which only root can read. A bundled font is read from
 * the assets of the APK, where it is as the engine reads it; an imported font is read from a copy
 * the engine exports into the cache directory of the application (`export`), made once and kept
 * until the system clears the cache or the font is removed. Typefaces are cached too, as fonts
 * with large character sets take a while to load.
 */
class FontPreviews(val context: Context, val export: suspend (LibraryFont, File) -> File) {
    val directory = File(context.cacheDir, DIRECTORY)
    val typefaces = ConcurrentHashMap<Key, Typeface>()
    private val exports = Mutex()

    /** The face of a font a preview is drawn with. */
    data class Key(val id: String, val weight: Int, val italic: Boolean)

    /**
     * A typeface of the first face of `font` at `weight`, with the `wght` axis set when the face
     * has one; `null` when it cannot be loaded (an imported font the engine cannot export now).
     */
    suspend fun typeface(font: LibraryFont, weight: Int = 400, italic: Boolean = font.italic): Typeface? {
        val key = Key(font.id, weight, italic)
        typefaces[key]?.let { return it }
        val builder = when (font.origin) {
            LibraryFont.Origin.BUNDLED -> Typeface.Builder(context.assets, "$ASSET_DIRECTORY/${font.name}")
            LibraryFont.Origin.IMPORTED -> Typeface.Builder(copy(font) ?: return null)
        }
        val typeface = withContext(Dispatchers.IO) {
            runCatching {
                builder.setTtcIndex(0).setWeight(weight).setItalic(italic)
                font.face?.weightAxis?.let { axis -> builder.setFontVariationSettings("'wght' ${weight.toFloat().coerceIn(axis.minimum, axis.maximum)}") }
                builder.build()
            }.getOrNull()
        } ?: return null
        typefaces[key] = typeface
        return typeface
    }

    /** The copy of an imported font in the cache, exported by the engine when there is none. */
    suspend fun copy(font: LibraryFont): File? = exports.withLock {
        val file = File(directory, "${font.id}.${font.extension}")
        if (withContext(Dispatchers.IO) { file.isFile }) return@withLock file
        runCatching {
            withContext(Dispatchers.IO) { directory.mkdirs() }
            export(font, directory)
        }.getOrNull()?.takeIf { it.isFile }
    }

    /** Forgets every font but those of `fonts`, and deletes their copies. */
    suspend fun retain(fonts: List<LibraryFont>) {
        val ids = fonts.map { it.id }.toSet()
        typefaces.keys.removeAll { it.id !in ids }
        withContext(Dispatchers.IO) {
            directory.listFiles().orEmpty().filter { it.name.substringBefore('.') !in ids }.forEach { it.delete() }
        }
    }

    companion object {
        const val ASSET_DIRECTORY = "fonts"
        const val DIRECTORY = "previews"
    }
}
