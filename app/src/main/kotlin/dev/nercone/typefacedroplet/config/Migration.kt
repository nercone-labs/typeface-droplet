package dev.nercone.typefacedroplet.config

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import java.io.File
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

/**
 * The files of a version of this application that kept the configuration, the library and the
 * choices about boots itself, in its files directory and its preferences. The engine takes them
 * over once (`typeface-droplet migrate`), and they are deleted afterwards (`finish`).
 *
 * The engine reads the configuration (`config.json`), the imported fonts (`fonts/<sha256>.<ext>`)
 * and their names (`library.json`) where that version left them; the choices kept in the
 * preferences are written for it to `legacy-settings.json` (`prepare`). Until `finish` deletes
 * them, every start finds the migration pending again, so that a migration that did not happen
 * (no privilege, an engine that failed) is tried again; one that happened is not repeated, as
 * the engine then has a configuration and changes nothing.
 */
class Migration(val context: Context, val preferences: SharedPreferences) {
    val directory: File = context.filesDir

    /** The choices of that version, as the engine reads them (`LegacySettings` of main.rs). */
    @Serializable
    data class Legacy(val bootHook: Boolean, val applyAfterBoot: Boolean, val applied: Boolean, val customized: Boolean, val names: Map<String, String>)

    /** Whether anything of that version is left. */
    fun pending(): Boolean = FILES.any { File(directory, it).exists() } || KEYS.any { preferences.contains(it) }

    /** Writes the choices of the preferences where the engine reads them. */
    fun prepare() {
        val names = preferences.getString(NAMES, null)?.let { text ->
            runCatching { Json.decodeFromString(MapSerializer(String.serializer(), String.serializer()), text) }.getOrNull()
        }.orEmpty()
        val legacy = Legacy(
            bootHook = preferences.getBoolean(BOOT_HOOK, true),
            applyAfterBoot = preferences.getBoolean(APPLY_AFTER_BOOT, true),
            applied = preferences.getBoolean(APPLIED, false),
            // A configuration of a version before the font selection counts as edited by hand.
            customized = preferences.getBoolean(CUSTOMIZED, File(directory, CONFIG).exists()),
            names = names,
        )
        DurableFile.write(File(directory, SETTINGS), Json.encodeToString(Legacy.serializer(), legacy))
    }

    /** Deletes what the engine has taken over. A configuration that version moved aside as unreadable stays. */
    fun finish() {
        for (name in FILES) File(directory, name).deleteRecursively()
        preferences.edit { KEYS.forEach { remove(it) } }
    }

    companion object {
        const val CONFIG = "config.json"
        const val SETTINGS = "legacy-settings.json"
        const val BOOT_HOOK = "bootHook"
        const val APPLY_AFTER_BOOT = "applyAtBoot"
        const val APPLIED = "applied"
        const val APPLIED_DIGEST = "appliedDigest"
        const val CUSTOMIZED = "customized"
        const val NAMES = "names"

        /** The files of that version: what the engine reads, and what only that version used. */
        val FILES = listOf(CONFIG, "applied-config.json", "applying-config.json", "library.json", "fonts", SETTINGS)
        val KEYS = listOf(BOOT_HOOK, APPLY_AFTER_BOOT, APPLIED, APPLIED_DIGEST, CUSTOMIZED, NAMES)
    }
}
