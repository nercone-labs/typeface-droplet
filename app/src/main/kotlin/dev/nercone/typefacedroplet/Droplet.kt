package dev.nercone.typefacedroplet

import android.content.Context
import android.net.Uri
import dev.nercone.typefacedroplet.config.Migration
import dev.nercone.typefacedroplet.config.Settings
import dev.nercone.typefacedroplet.config.Slot
import dev.nercone.typefacedroplet.engine.AfterBootReport
import dev.nercone.typefacedroplet.engine.AppliedReport
import dev.nercone.typefacedroplet.engine.Engine
import dev.nercone.typefacedroplet.engine.EngineResult
import dev.nercone.typefacedroplet.engine.FamilyInfo
import dev.nercone.typefacedroplet.engine.ImportReport
import dev.nercone.typefacedroplet.engine.RevertReport
import dev.nercone.typefacedroplet.engine.SettingsReport
import dev.nercone.typefacedroplet.engine.SoftRestartReport
import dev.nercone.typefacedroplet.engine.StateReport
import dev.nercone.typefacedroplet.engine.UninstallReport
import dev.nercone.typefacedroplet.engine.VersionReport
import dev.nercone.typefacedroplet.engine.WorkspaceReport
import dev.nercone.typefacedroplet.library.FontPreviews
import dev.nercone.typefacedroplet.privilege.Privilege
import dev.nercone.typefacedroplet.privilege.PrivilegeChoice
import dev.nercone.typefacedroplet.privilege.PrivilegeException
import dev.nercone.typefacedroplet.privilege.PrivilegeSelection
import dev.nercone.typefacedroplet.privilege.PrivilegeSelector
import dev.nercone.typefacedroplet.privilege.RootPrivilege
import dev.nercone.typefacedroplet.privilege.ShizukuPrivilege
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The application: the engine and the privileges that run it, with the operations the user
 * interface and the workers share. The engine keeps the configuration, the library and the
 * settings; `workspace` is the last of them it reported, which every command that changes them
 * returns.
 *
 * Operations that change the system are serialized (`operations`), and once the engine was
 * started they run to their end even when their caller is cancelled: the engine cannot be
 * stopped half-way, and what it reports must still be shown. Edits are serialized too (`edits`),
 * so that the reports reach `workspace` in the order the engine made them.
 */
class Droplet(val context: Context) {
    val engine = Engine(context)
    val settings = Settings(context)
    val migration = Migration(context, settings.preferences)
    val shizuku = ShizukuPrivilege(context)
    val selector = PrivilegeSelector(shizuku, RootPrivilege())
    val previews = FontPreviews(context) { font, directory -> File(engine.exportFont(privilege(), font.id, directory).value.path) }
    val operations = Mutex()
    val edits = Mutex()
    private val migrating = Mutex()
    private val state = MutableStateFlow<WorkspaceReport?>(null)
    val workspace: StateFlow<WorkspaceReport?> = state

    /** Makes `report` the workspace shown, and lets go of the previews of fonts it no longer has. */
    suspend fun publish(report: WorkspaceReport) {
        state.value = report
        previews.retain(report.fonts)
    }

    /**
     * Hands the files of an earlier version of this application to the engine, if there are any,
     * before anything else reads the workspace: a reading creates a configuration, after which
     * the engine takes nothing over. The files are deleted once the engine has them.
     */
    suspend fun migrate(privilege: Privilege) = migrating.withLock {
        if (!withContext(Dispatchers.IO) { migration.pending() }) return@withLock
        withContext(NonCancellable) {
            withContext(Dispatchers.IO) { migration.prepare() }
            engine.migrate(privilege, migration.directory)
            withContext(Dispatchers.IO) { migration.finish() }
        }
    }

    /** Everything the screens show, read with `privilege` that the caller already selected. */
    suspend fun state(privilege: Privilege): EngineResult<StateReport> {
        migrate(privilege)
        val result = edits.withLock { engine.state(privilege) }
        publish(result.value.workspace)
        return result
    }

    suspend fun version(): EngineResult<VersionReport> = engine.version()

    /**
     * Chooses the privilege. With `interactive`, a missing permission is asked for while the
     * user is here, once: Shizuku keeps no refusal, so a declined permission is remembered and
     * not asked for again. Callers that run without the user, such as the boot worker, leave
     * `interactive` false.
     */
    suspend fun selectPrivilege(interactive: Boolean = false): PrivilegeSelection {
        val values = settings.values.value
        val selection = selector.select(values.privilege, interactive && !values.permissionDeclined)
        if (selection.declined) settings.update { it.copy(permissionDeclined = true) }
        return selection
    }

    /** Whether the privilege choice may use Shizuku, and a Shizuku binder may arrive. */
    fun awaitsShizuku(): Boolean = settings.values.value.privilege != PrivilegeChoice.ROOT && shizuku.mayStart()

    /**
     * Waits for a privilege when a worker starts before it: Shizuku may start after this
     * application. It is waited for only when nothing else can run the engine now, so that a
     * privilege that is available at once is not kept waiting for one that may never start.
     */
    suspend fun awaitPrivilege() {
        if (awaitsShizuku() && selectPrivilege().privilege == null) shizuku.awaitBinder(BINDER_TIMEOUT_MILLIS)
    }

    suspend fun privilege(): Privilege = selectPrivilege().privilege ?: throw PrivilegeException("no privilege can run the engine as root")

    /** The font families of the system documents, each with the rule of the configuration being edited that matches it. */
    suspend fun families(privilege: Privilege): EngineResult<List<FamilyInfo>> = engine.families(privilege)

    /** Applies the configuration being edited; the engine installs or removes the boot hook after it, as the settings say. */
    suspend fun apply(): EngineResult<AppliedReport> = system { engine.apply(it) }

    /**
     * Applies the configuration applied last after a boot, unless the engine finds it applied
     * already (by the boot hook or its service), nothing applied, or applying after a boot turned
     * off. The files of an earlier version are taken over first, with the choices they hold.
     */
    suspend fun applyAfterBoot(): EngineResult<AfterBootReport> = system { engine.afterBoot(it) }

    suspend fun revert(): EngineResult<RevertReport> = system { engine.revert(it) }

    suspend fun softRestart(): EngineResult<SoftRestartReport> = system { engine.softRestart(it) }

    /**
     * Restores the device as it was before this application was used and removes everything the
     * engine keeps outside the application (its store, the boot hook and its service), before the
     * application itself is uninstalled; what the application keeps the system removes with it.
     */
    suspend fun uninstall(): EngineResult<UninstallReport> = system(migrating = false) { privilege ->
        val result = engine.uninstall(privilege)
        state.value = null
        withContext(Dispatchers.IO) { previews.directory.deleteRecursively() }
        result
    }

    /** After an update: the files of the earlier version are taken over, and the boot hook gets the engine of this one. */
    suspend fun updated(): EngineResult<StateReport> = system { privilege ->
        val state = state(privilege)
        if (state.value.workspace.settings.bootHook && state.value.status.hook.installed) engine.installHook(privilege)
        state
    }

    /** Turns the boot hook on or off: the engine installs or removes it at once. */
    suspend fun setBootHook(enabled: Boolean): EngineResult<SettingsReport> = system { privilege ->
        val result = engine.setBootHook(privilege, enabled)
        state.value?.let { state.value = it.copy(settings = result.value.settings) }
        result
    }

    suspend fun setApplyAfterBoot(enabled: Boolean): EngineResult<SettingsReport> = edit { privilege ->
        val result = engine.setApplyAfterBoot(privilege, enabled)
        state.value?.let { state.value = it.copy(settings = result.value.settings) }
        result
    }

    /**
     * Imports the font of `uri`. The engine reads files, not content: the font is copied into the
     * cache directory first, where the privileged engine can read it, and the copy is deleted
     * once the engine has its own.
     */
    suspend fun importFont(uri: Uri, name: String): ImportReport {
        val privilege = privilege()
        migrate(privilege)
        val file = withContext(Dispatchers.IO) { File.createTempFile("import-", ".font", File(context.cacheDir, IMPORTS).apply { mkdirs() }) }
        try {
            withContext(Dispatchers.IO) {
                val input = context.contentResolver.openInputStream(uri) ?: throw IOException("cannot open $uri")
                input.use { stream -> FileOutputStream(file).use { stream.copyTo(it, BUFFER_SIZE) } }
            }
            return edits.withLock {
                withContext(NonCancellable) {
                    val result = engine.importFont(privilege, file, name).value
                    publish(result.workspace)
                    result
                }
            }
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { file.delete() }
        }
    }

    suspend fun removeFont(id: String) = workspaceEdit { engine.removeFont(it, id) }

    suspend fun rename(id: String, name: String?) = workspaceEdit { engine.renameFont(it, id, name) }

    suspend fun select(slot: Slot, font: String?) = workspaceEdit { engine.select(it, slot, font) }

    suspend fun reset() = workspaceEdit { engine.reset(it) }

    /** Runs an engine command that edits the workspace, and shows what it reports. */
    suspend fun workspaceEdit(command: suspend (Privilege) -> EngineResult<WorkspaceReport>): EngineResult<WorkspaceReport> = edit { privilege ->
        val result = command(privilege)
        publish(result.value)
        result
    }

    /** Runs `block`, an edit that changes no system state, with the privilege, after the edits before it. */
    private suspend fun <T> edit(block: suspend (Privilege) -> T): T {
        val privilege = privilege()
        migrate(privilege)
        return edits.withLock { withContext(NonCancellable) { block(privilege) } }
    }

    /**
     * Runs `block`, an operation on the system, with the privilege, alone and to its end. The
     * files of an earlier version are taken over first (`migrate`): an operation may read the
     * workspace. Uninstalling, which removes the store, does without (`migrating` false).
     */
    private suspend fun <T> system(migrating: Boolean = true, block: suspend (Privilege) -> T): T = operations.withLock {
        val privilege = privilege()
        withContext(NonCancellable) {
            if (migrating) migrate(privilege)
            block(privilege)
        }
    }

    companion object {
        /** The directory of the cache where fonts to import are copied for the engine. */
        const val IMPORTS = "imports"
        const val BUFFER_SIZE = 256 * 1024
        const val BINDER_TIMEOUT_MILLIS = 120_000L
    }
}
