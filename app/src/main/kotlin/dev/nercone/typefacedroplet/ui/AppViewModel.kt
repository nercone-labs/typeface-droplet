package dev.nercone.typefacedroplet.ui

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.nercone.typefacedroplet.Droplet
import dev.nercone.typefacedroplet.DropletApplication
import dev.nercone.typefacedroplet.config.Selection
import dev.nercone.typefacedroplet.config.Settings
import dev.nercone.typefacedroplet.config.Slot
import dev.nercone.typefacedroplet.engine.AppliedReport
import dev.nercone.typefacedroplet.engine.Config
import dev.nercone.typefacedroplet.engine.EngineException
import dev.nercone.typefacedroplet.engine.EngineResult
import dev.nercone.typefacedroplet.engine.EngineSettings
import dev.nercone.typefacedroplet.engine.FamilyInfo
import dev.nercone.typefacedroplet.engine.ImportReport
import dev.nercone.typefacedroplet.engine.LogLine
import dev.nercone.typefacedroplet.engine.Role
import dev.nercone.typefacedroplet.engine.Rule
import dev.nercone.typefacedroplet.engine.StatusReport
import dev.nercone.typefacedroplet.engine.VersionReport
import dev.nercone.typefacedroplet.engine.WorkspaceReport
import dev.nercone.typefacedroplet.library.LibraryFont
import dev.nercone.typefacedroplet.privilege.PrivilegeChoice
import dev.nercone.typefacedroplet.privilege.PrivilegeSelection
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * An operation the user started, shown while it runs. Only one operation on the system runs at a
 * time; imports run beside them (`UiState.imports`), as they change nothing on the system.
 */
enum class Operation { PREPARING, CHECKING, APPLYING, REVERTING, RESTARTING, IMPORTING, CONFIGURING_BOOT, UNINSTALLING }

/** What the user is told about the last operation. */
sealed interface Outcome {
    data class Applied(val applied: AppliedReport) : Outcome
    data object Reverted : Outcome
    data object Restarting : Outcome
    data class Imported(val imported: ImportReport) : Outcome

    /** The engine restored the device and removed its files; the system uninstaller is shown next. */
    data object Uninstalled : Outcome

    /** The stored configuration could not be read; it was kept as `name`, and the recommended one is in use. */
    data class ConfigSetAside(val name: String) : Outcome

    /** `kind` is the kind of the engine error, such as `restricted`, or `null` for other errors. */
    data class Failed(val text: String, val kind: String?, val log: List<LogLine> = emptyList()) : Outcome {
        val restricted: Boolean get() = kind == EngineException.RESTRICTED

        companion object {
            fun of(error: Exception): Failed = when (error) {
                is EngineException -> Failed(error.message.orEmpty(), error.kind, error.log)
                else -> Failed(error.message ?: error.toString(), null)
            }
        }
    }
}

/** The font families of the system documents, read once they are first needed. */
data class Families(val list: List<FamilyInfo>? = null, val loading: Boolean = false, val error: String? = null)

data class UiState(
    /** Whether the configuration was read (or failed to be, which `statusError` tells). */
    val ready: Boolean = false,
    val operation: Operation? = null,
    val privilege: PrivilegeSelection? = null,
    val status: StatusReport? = null,
    /** The engine, as it reports its version. */
    val engine: VersionReport? = null,
    /** Why the state could not be read last, while a privilege is available. */
    val statusError: Outcome.Failed? = null,
    val outcome: Outcome? = null,
    val log: List<LogLine> = emptyList(),
    /** Whether the engine log is shown. */
    val logShown: Boolean = false,
    val families: Families = Families(),
    /** How many imports of fonts run. */
    val imports: Int = 0,
) {
    /** Whether an operation that needs root can be started now. */
    val idle: Boolean get() = ready && operation == null && privilege?.privilege != null

    /** What the frame tells is running: the operation, or else an import. */
    val activity: Operation? get() = operation ?: Operation.IMPORTING.takeIf { imports > 0 }
}

/**
 * What every screen shows: the state of the operations and of the system, the configuration,
 * the library and the settings as the engine reported them last, and the preferences of the
 * application, read together so that a screen never mixes two moments.
 */
data class ScreenData(val state: UiState, val workspace: WorkspaceReport?, val app: Settings.Values) {
    val config: Config? get() = workspace?.config
    val fonts: List<LibraryFont> get() = workspace?.fonts.orEmpty()
    val settings: EngineSettings get() = workspace?.settings ?: EngineSettings()
    val selection: Selection by lazy { Selection.of(workspace?.selection.orEmpty()) }

    /**
     * Whether the configuration changed since it was last applied, while it is applied: the
     * screens then offer to apply it again. The engine compares (`WorkspaceReport.pending`).
     */
    val pending: Boolean get() = workspace?.pending == true && state.status?.applied == true
}

class AppViewModel(application: Application) : AndroidViewModel(application) {
    val droplet: Droplet = (application as DropletApplication).droplet
    val workspace: StateFlow<WorkspaceReport?> = droplet.workspace
    val settings: StateFlow<Settings.Values> = droplet.settings.values
    val state = MutableStateFlow(UiState())

    init {
        run(Operation.PREPARING) {
            // Shizuku sends its binder once this application comes to the foreground; choosing
            // before it arrives would pass it over for su without asking for its permission.
            if (droplet.awaitsShizuku()) droplet.shizuku.awaitBinder(SHIZUKU_BINDER_TIMEOUT_MILLIS)
            check(interactive = true)
        }
    }

    /**
     * Runs `block` as `operation`, unless another operation runs. A failure becomes the outcome,
     * with the engine log of the attempt, and the state is read again: an operation that failed
     * half-way may have changed it, and the screens must not show the state from before.
     */
    fun run(operation: Operation, block: suspend () -> Unit) {
        if (state.value.operation != null && operation != Operation.PREPARING) return
        state.update { it.copy(operation = operation, outcome = if (operation in UNCHANGING) it.outcome else null) }
        viewModelScope.launch {
            try {
                block()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error)
                if (operation !in UNCHANGING) {
                    try {
                        check()
                    } catch (again: CancellationException) {
                        throw again
                    } catch (_: Exception) {
                        // The failure of the operation is what the user is told; a reading
                        // that fails as well must not end the application.
                    }
                }
            } finally {
                state.update { it.copy(operation = null) }
            }
        }
    }

    /**
     * Reads the privilege, then the engine, the system and the configuration with it. With
     * `interactive`, a missing permission is asked for while the user is here; after an
     * operation, no dialog is shown. A failure to read is kept apart from the outcome of the
     * operation, which stays as it was, except for a restricted root, which the frame explains
     * with a dialog of its own. The engine log of the failed reading becomes the log. The screens
     * leave "getting ready" in any case: they must not wait for something that will not come.
     */
    suspend fun check(interactive: Boolean = false) {
        try {
            read(interactive)
        } finally {
            state.update { it.copy(ready = true) }
        }
    }

    private suspend fun read(interactive: Boolean) {
        val selection = try {
            droplet.selectPrivilege(interactive)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            // A privilege that fails while it is asked (a Shizuku binder that died in between)
            // leaves nothing known: told as a reading that failed, with Check again.
            state.update { it.copy(privilege = null, status = null, statusError = Outcome.Failed.of(error)) }
            return
        }
        state.update { it.copy(privilege = selection) }
        val privilege = selection.privilege
        if (privilege == null) {
            state.update { it.copy(status = null, statusError = null) }
            readVersion()
            return
        }
        try {
            val result = droplet.state(privilege).value
            val setAside = result.workspace.setAside
            state.update {
                it.copy(
                    status = result.status,
                    engine = result.engine,
                    statusError = null,
                    // A configuration moved aside is told once, unless something else is told.
                    outcome = if (setAside != null && it.outcome == null) Outcome.ConfigSetAside(setAside.substringAfterLast('/')) else it.outcome,
                )
            }
            // The families follow the rules of the configuration, which the reading may have changed.
            if (state.value.families.list != null) refreshFamilies()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            val failure = Outcome.Failed.of(error)
            state.update {
                it.copy(
                    status = null,
                    statusError = failure,
                    outcome = if (failure.restricted) failure else it.outcome,
                    log = (error as? EngineException)?.log ?: it.log,
                )
            }
            readVersion()
        }
    }

    /** The version of the engine, which needs no privilege, for the screens that tell it. */
    private suspend fun readVersion() {
        if (state.value.engine != null) return
        try {
            val version = droplet.version().value
            state.update { it.copy(engine = version) }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            // Told as unknown.
        }
    }

    /** Reads the privilege and the system again. */
    fun recheck() = run(Operation.CHECKING) { check(interactive = true) }

    fun grantShizuku() = run(Operation.CHECKING) {
        droplet.settings.update { it.copy(permissionDeclined = false) }
        droplet.shizuku.requestPermission()
        check()
    }

    /** Ends an operation that the user started: tells its outcome, with its log, and reads the system again. */
    suspend fun finish(outcome: Outcome?, log: List<LogLine>) {
        state.update { it.copy(outcome = outcome ?: it.outcome, log = log) }
        check()
    }

    fun apply() = run(Operation.APPLYING) {
        val applied = droplet.apply()
        finish(Outcome.Applied(applied.value), applied.log)
    }

    fun revert() = run(Operation.REVERTING) {
        val result = droplet.revert()
        finish(Outcome.Reverted, result.log)
    }

    /** Restarts the system services; nothing is read afterwards, as this application ends with them. */
    fun softRestart() = run(Operation.RESTARTING) {
        val result = droplet.softRestart()
        state.update { it.copy(outcome = Outcome.Restarting, log = result.log) }
    }

    /**
     * Restores the device and removes what the engine keeps, then `onDone` shows the system
     * uninstaller. Should the user keep the application after all, it starts over as at its
     * first start.
     */
    fun uninstall(onDone: () -> Unit) = run(Operation.UNINSTALLING) {
        val result = droplet.uninstall()
        state.update { it.copy(outcome = Outcome.Uninstalled, log = result.log, status = null, families = Families()) }
        onDone()
    }

    /**
     * Reads the font families of the system once, for the families of the customization. It
     * runs apart from the operations (it changes nothing and needs no exclusive access), so that
     * an operation running when the families are first needed does not keep them from loading.
     * A failure is kept and shown, with a way to try again (`retryFamilies`).
     */
    fun loadFamilies() {
        val current = state.value
        if (current.privilege?.privilege == null) return
        if (current.families.list != null || current.families.loading || current.families.error != null) return
        state.update { it.copy(families = Families(loading = true)) }
        viewModelScope.launch { readFamilies() }
    }

    fun retryFamilies() {
        state.update { it.copy(families = Families()) }
        loadFamilies()
    }

    /** Reads the families again, keeping the ones shown until then: which rule matches each follows the rules. */
    private fun refreshFamilies() {
        if (state.value.families.loading) return
        state.update { it.copy(families = it.families.copy(loading = true)) }
        viewModelScope.launch { readFamilies() }
    }

    private suspend fun readFamilies() {
        try {
            val privilege = state.value.privilege?.privilege ?: throw IllegalStateException("no privilege")
            val result = droplet.families(privilege)
            state.update { it.copy(families = Families(list = result.value)) }
        } catch (error: CancellationException) {
            state.update { it.copy(families = it.families.copy(loading = false)) }
            throw error
        } catch (error: Exception) {
            state.update { it.copy(families = Families(error = Outcome.Failed.of(error).text)) }
        }
    }

    /** The name the provider gives `uri`, or its last path segment. A provider may be slow, so it is asked off the main thread. */
    suspend fun displayName(uri: Uri): String = withContext(Dispatchers.IO) {
        val resolver = getApplication<Application>().contentResolver
        val name = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
        }.getOrNull()
        name ?: uri.lastPathSegment.orEmpty()
    }

    /**
     * Imports the font of `uri`. An import changes nothing on the system, so it runs beside the
     * operations: a file the user picked while the system was being read must not be dropped.
     */
    fun importFont(uri: Uri) {
        state.update { it.copy(imports = it.imports + 1) }
        viewModelScope.launch {
            try {
                val imported = droplet.importFont(uri, displayName(uri))
                state.update { it.copy(outcome = Outcome.Imported(imported), log = emptyList()) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error)
            } finally {
                state.update { it.copy(imports = it.imports - 1) }
            }
        }
    }

    /**
     * Runs an edit of the configuration, the library or the settings, which touches no system
     * state, at once and independently of operations; a failure becomes the outcome. Edits of
     * the rules change which rule matches each family, so the families are read again then.
     */
    fun edit(rules: Boolean = false, block: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                block()
                if (rules && state.value.families.list != null) refreshFamilies()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error)
            }
        }
    }

    /** Tells `error` as the outcome, with the engine log of the attempt (none for another error). */
    fun report(error: Exception) {
        val failure = Outcome.Failed.of(error)
        state.update { it.copy(outcome = failure, log = failure.log) }
    }

    fun removeFont(id: String) = edit(rules = true) { droplet.removeFont(id) }

    /** The pending change of a font name: names are typed a character at a time. */
    private var renaming: Job? = null

    fun rename(id: String, name: String?) {
        renaming?.cancel()
        renaming = viewModelScope.launch {
            delay(RENAME_DELAY_MILLIS)
            withContext(NonCancellable) {
                try {
                    droplet.rename(id, name)
                } catch (error: Exception) {
                    report(error)
                }
            }
        }
    }

    fun select(slot: Slot, font: String?) = edit(rules = true) { droplet.select(slot, font) }

    fun setRole(name: String, role: Role) = edit(rules = true) { droplet.workspaceEdit { droplet.engine.setRole(it, name, role) } }

    fun removeRole(name: String) = edit(rules = true) { droplet.workspaceEdit { droplet.engine.removeRole(it, name) } }

    /** Adds `rule`, or puts it in the place of `original`. */
    fun saveRule(original: Rule?, rule: Rule) = edit(rules = true) {
        droplet.workspaceEdit { if (original == null) droplet.engine.addRule(it, rule) else droplet.engine.replaceRule(it, original, rule) }
    }

    fun removeRule(rule: Rule) = edit(rules = true) { droplet.workspaceEdit { droplet.engine.removeRule(it, rule) } }

    fun moveRule(rule: Rule, offset: Int) = edit(rules = true) { droplet.workspaceEdit { droplet.engine.moveRule(it, rule, offset) } }

    fun assign(family: String, role: String?, font: String?) = edit(rules = true) { droplet.workspaceEdit { droplet.engine.assign(it, family, role, font) } }

    fun setComponent(component: String, enabled: Boolean) = edit { droplet.workspaceEdit { droplet.engine.setComponent(it, component, enabled) } }

    fun setRestart(target: String, enabled: Boolean) = edit { droplet.workspaceEdit { droplet.engine.setRestart(it, target, enabled) } }

    fun setGuard(seconds: Int) = edit { droplet.workspaceEdit { droplet.engine.setGuard(it, seconds) } }

    fun setUnknownVersions(allowed: Boolean) = edit { droplet.workspaceEdit { droplet.engine.setUnknownVersions(it, allowed) } }

    fun reset() = edit(rules = true) { droplet.reset() }

    /** Changes the privilege choice and reads the system with it; refused while an operation runs, which would keep the old reading. */
    fun setPrivilegeChoice(choice: PrivilegeChoice) {
        if (state.value.operation != null) return
        droplet.settings.update { it.copy(privilege = choice, permissionDeclined = false) }
        recheck()
    }

    fun setBootHook(enabled: Boolean) = run(Operation.CONFIGURING_BOOT) {
        val result: EngineResult<*> = droplet.setBootHook(enabled)
        finish(null, result.log)
    }

    fun setApplyAfterBoot(enabled: Boolean) = edit { droplet.setApplyAfterBoot(enabled) }

    fun setNotificationsAsked() = droplet.settings.update { it.copy(notificationsAsked = true) }

    fun dismissOutcome() = state.update { it.copy(outcome = null) }

    fun showLog(shown: Boolean) = state.update { it.copy(logShown = shown) }

    /** Shows `text` as a failure that happened outside an operation. */
    fun fail(text: String) = state.update { it.copy(outcome = Outcome.Failed(text, null)) }

    companion object {
        const val RENAME_DELAY_MILLIS = 600L
        const val SHIZUKU_BINDER_TIMEOUT_MILLIS = 2_000L

        /** The operations that change nothing on the system, and keep the outcome told before them. */
        val UNCHANGING = setOf(Operation.PREPARING, Operation.CHECKING)
    }
}
