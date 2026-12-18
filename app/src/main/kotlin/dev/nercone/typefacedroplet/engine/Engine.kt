package dev.nercone.typefacedroplet.engine

import android.content.Context
import dev.nercone.typefacedroplet.config.Slot
import dev.nercone.typefacedroplet.privilege.Privilege
import dev.nercone.typefacedroplet.privilege.ProcessRunner
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer

/**
 * The Rust engine (`typeface-droplet`), packaged as `libtypeface-droplet.so` in the native library
 * directory. It keeps the library, the configuration being edited and the settings in its store,
 * and does everything this application offers; each method here runs one of its commands (see
 * `typeface-droplet --help`), through a `Privilege` when the command reads or changes the store or
 * the system. The application keeps nothing of its own but how it reaches the engine.
 */
class Engine(val context: Context) {
    val executable: String = File(context.nativeLibraryDir(), EXECUTABLE).absolutePath
    val json = EngineJson.json

    /** Runs the engine as the application, for the commands that need no privilege. */
    suspend fun <T> run(arguments: List<String>, serializer: KSerializer<T>, timeoutMillis: Long = TIMEOUT_MILLIS): EngineResult<T> =
        withContext(Dispatchers.IO) {
            EngineProtocol.read(json, ProcessRunner.result(listOf(executable) + arguments, timeoutMillis), serializer)
        }

    /**
     * Runs the engine through `privilege`, with the store and the package of this application.
     * The response is decoded off the main thread too: the families of the system or a long log
     * make a document of hundreds of kilobytes.
     */
    suspend fun <T> run(privilege: Privilege, arguments: List<String>, serializer: KSerializer<T>, timeoutMillis: Long = TIMEOUT_MILLIS): EngineResult<T> =
        withContext(Dispatchers.IO) {
            val command = listOf(executable) + arguments + listOf("--store", STORE, "--package", context.packageName)
            EngineProtocol.read(json, privilege.execute(command, timeoutMillis), serializer)
        }

    suspend fun version(): EngineResult<VersionReport> = run(listOf("version"), VersionReport.serializer())

    /** The engine, the system and the configuration being edited, read together. */
    suspend fun state(privilege: Privilege): EngineResult<StateReport> = run(privilege, listOf("state"), StateReport.serializer(), LONG_TIMEOUT_MILLIS)

    suspend fun status(privilege: Privilege): EngineResult<StatusReport> = run(privilege, listOf("status"), StatusReport.serializer())

    suspend fun families(privilege: Privilege): EngineResult<List<FamilyInfo>> = run(privilege, listOf("families"), ListSerializer(FamilyInfo.serializer()))

    /** Applies the configuration being edited, and installs or removes the boot hook as the settings say. */
    suspend fun apply(privilege: Privilege): EngineResult<AppliedReport> = run(privilege, listOf("apply"), AppliedReport.serializer(), LONG_TIMEOUT_MILLIS)

    suspend fun afterBoot(privilege: Privilege): EngineResult<AfterBootReport> = run(privilege, listOf("after-boot"), AfterBootReport.serializer(), LONG_TIMEOUT_MILLIS)

    suspend fun revert(privilege: Privilege): EngineResult<RevertReport> = run(privilege, listOf("revert"), RevertReport.serializer())

    /** Restarts the framework; the guard watches it for the seconds of the configuration. */
    suspend fun softRestart(privilege: Privilege): EngineResult<SoftRestartReport> = run(privilege, listOf("soft-restart"), SoftRestartReport.serializer())

    /** Restores the device as it was before TypeFace Droplet was used, and removes the store, the boot hook and its service. */
    suspend fun uninstall(privilege: Privilege): EngineResult<UninstallReport> = run(privilege, listOf("uninstall"), UninstallReport.serializer(), LONG_TIMEOUT_MILLIS)

    /** Installs the boot hook again (with a copy of this engine), after an update of the application. */
    suspend fun installHook(privilege: Privilege): EngineResult<BootHook> = run(privilege, listOf("hook", "install"), BootHook.serializer())

    /** Takes over the files of a version of the application that kept them itself (see `Migration`). */
    suspend fun migrate(privilege: Privilege, directory: File): EngineResult<MigrationReport> =
        run(privilege, listOf("migrate", directory.absolutePath), MigrationReport.serializer(), LONG_TIMEOUT_MILLIS)

    /** Imports a font file, which the engine copies into its store. */
    suspend fun importFont(privilege: Privilege, file: File, name: String): EngineResult<ImportReport> =
        run(privilege, listOf("library", "import", file.absolutePath, "--name", name), ImportReport.serializer(), LONG_TIMEOUT_MILLIS)

    suspend fun removeFont(privilege: Privilege, id: String): EngineResult<WorkspaceReport> = edit(privilege, listOf("library", "remove", id))

    /** Sets the family name written into a font, or with `null` the name the configuration gives it. */
    suspend fun renameFont(privilege: Privilege, id: String, name: String?): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("library", "rename", id) + listOfNotNull(name))

    /** Copies a font of the library into `directory`, owned by and labeled as `directory`. */
    suspend fun exportFont(privilege: Privilege, id: String, directory: File): EngineResult<ExportReport> =
        run(privilege, listOf("library", "export", id, "--to", directory.absolutePath), ExportReport.serializer(), LONG_TIMEOUT_MILLIS)

    suspend fun select(privilege: Privilege, slot: Slot, font: String?): EngineResult<WorkspaceReport> = edit(privilege, listOf("select", slot.argument) + listOfNotNull(font))

    suspend fun reset(privilege: Privilege): EngineResult<WorkspaceReport> = edit(privilege, listOf("config", "reset"))

    /** Replaces the role `name` with `role` (renaming it in every rule), or adds `role`. */
    suspend fun setRole(privilege: Privilege, name: String, role: Role): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "role", "set", name, json.encodeToString(Role.serializer(), role)))

    suspend fun removeRole(privilege: Privilege, name: String): EngineResult<WorkspaceReport> = edit(privilege, listOf("config", "role", "remove", name))

    suspend fun addRule(privilege: Privilege, rule: Rule): EngineResult<WorkspaceReport> = edit(privilege, listOf("config", "rule", "add", encode(rule)))

    suspend fun replaceRule(privilege: Privilege, original: Rule, rule: Rule): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "rule", "replace", encode(original), encode(rule)))

    suspend fun removeRule(privilege: Privilege, rule: Rule): EngineResult<WorkspaceReport> = edit(privilege, listOf("config", "rule", "remove", encode(rule)))

    suspend fun moveRule(privilege: Privilege, rule: Rule, offset: Int): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "rule", "move", encode(rule), "--by", offset.toString()))

    /** Gives the named family `family` the role `role`, or else a role of its own with `font`, by a rule that goes first. */
    suspend fun assign(privilege: Privilege, family: String, role: String?, font: String?): EngineResult<WorkspaceReport> {
        val choice = when {
            role != null -> listOf("--role", role)
            font != null -> listOf("--font", font)
            else -> throw IllegalArgumentException("an assignment needs a role or a font")
        }
        return edit(privilege, listOf("config", "assign", family) + choice)
    }

    suspend fun setComponent(privilege: Privilege, component: String, enabled: Boolean): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "component", if (enabled) "add" else "remove", component))

    suspend fun setRestart(privilege: Privilege, target: String, enabled: Boolean): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "restart", if (enabled) "add" else "remove", target))

    suspend fun setGuard(privilege: Privilege, seconds: Int): EngineResult<WorkspaceReport> = edit(privilege, listOf("config", "guard", seconds.toString()))

    suspend fun setUnknownVersions(privilege: Privilege, allowed: Boolean): EngineResult<WorkspaceReport> =
        edit(privilege, listOf("config", "unknown-versions", switch(allowed)))

    /** Turns the boot hook on or off; the engine installs or removes it at once. */
    suspend fun setBootHook(privilege: Privilege, enabled: Boolean): EngineResult<SettingsReport> =
        run(privilege, listOf("settings", "set", "boot-hook", switch(enabled)), SettingsReport.serializer())

    suspend fun setApplyAfterBoot(privilege: Privilege, enabled: Boolean): EngineResult<SettingsReport> =
        run(privilege, listOf("settings", "set", "apply-after-boot", switch(enabled)), SettingsReport.serializer())

    private suspend fun edit(privilege: Privilege, arguments: List<String>): EngineResult<WorkspaceReport> = run(privilege, arguments, WorkspaceReport.serializer())

    private fun encode(rule: Rule): String = json.encodeToString(Rule.serializer(), rule)

    private fun switch(on: Boolean): String = if (on) "on" else "off"

    companion object {
        const val EXECUTABLE = "libtypeface-droplet.so"
        const val STORE = "/data/adb/typeface-droplet"
        const val TIMEOUT_MILLIS = 60_000L

        /** Applying and importing copy fonts, which may take minutes for large fonts on slow storage. */
        const val LONG_TIMEOUT_MILLIS = 10 * 60_000L

        private fun Context.nativeLibraryDir(): String = applicationInfo.nativeLibraryDir
    }
}
