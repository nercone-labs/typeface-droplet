package dev.nercone.typefacedroplet.library

import dev.nercone.typefacedroplet.engine.FaceInfo
import dev.nercone.typefacedroplet.engine.FontInfo
import dev.nercone.typefacedroplet.engine.FontSource
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A font the user can choose, as the engine lists it (crates/typeface-droplet/src/library.rs). */
@Serializable
data class LibraryFont(
    /** The SHA-256 of the font bytes; the id of the font in configurations. */
    val id: String,
    /** Where the engine reads the font: a range of the APK for a bundled font, its copy in the store for an imported one. */
    val source: FontSource,
    val info: FontInfo,
    val origin: Origin,
    /** For a bundled font: its asset name under `fonts/`. For an imported font: the name of the file it was imported from. */
    val name: String,
) {
    @Serializable
    enum class Origin {
        @SerialName("bundled") BUNDLED,
        @SerialName("imported") IMPORTED,
    }

    val face: FaceInfo? get() = info.faces.firstOrNull()

    /** The name shown to users: family and subfamily of the first face, which tells upright and italic apart. */
    val label: String
        get() = face?.let { face -> listOfNotNull(face.family, face.subfamily?.takeIf { it != "Regular" }).joinToString(" ") }?.ifEmpty { null } ?: name

    /** Whether the first face is italic. */
    val italic: Boolean get() = face?.italic == true

    /** The extension of its file, which names its format (`ttf`, `otf`, `ttc`). */
    val extension: String get() = info.format
}
