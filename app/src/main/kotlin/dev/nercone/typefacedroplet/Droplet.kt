package dev.nercone.typefacedroplet

import android.content.Context
import android.net.Uri
import dev.nercone.typefacedroplet.config.ConfigRepository
import dev.nercone.typefacedroplet.config.Selection
import dev.nercone.typefacedroplet.config.Settings
import dev.nercone.typefacedroplet.config.Slot
import dev.nercone.typefacedroplet.engine.ApplyReport
import dev.nercone.typefacedroplet.engine.BootHook
import dev.nercone.typefacedroplet.engine.Config
import dev.nercone.typefacedroplet.engine.Engine
import dev.nercone.typefacedroplet.engine.EngineException
import dev.nercone.typefacedroplet.engine.EngineResult
import dev.nercone.typefacedroplet.engine.FamilyInfo
import dev.nercone.typefacedroplet.engine.LogLine
import dev.nercone.typefacedroplet.engine.RevertReport
import dev.nercone.typefacedroplet.engine.SoftRestartReport
import dev.nercone.typefacedroplet.engine.StatusReport
import dev.nercone.typefacedroplet.library.FontLibrary
import dev.nercone.typefacedroplet.library.LibraryFont
import dev.nercone.typefacedroplet.privilege.Privilege
import dev.nercone.typefacedroplet.privilege.PrivilegeChoice
import dev.nercone.typefacedroplet.privilege.PrivilegeException
import dev.nercone.typefacedroplet.privilege.PrivilegeSelection
import dev.nercone.typefacedroplet.privilege.PrivilegeSelector
import dev.nercone.typefacedroplet.privilege.RootPrivilege
import dev.nercone.typefacedroplet.privilege.ShizukuPrivilege
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The application: the engine, the font library, the configuration, the settings and the
 * privileges, with the operations the user interface and the boot worker share.
 *
 * Operations that change the system are serialized (`operations`), and once the engine was
 * started they run to their end even when their caller is cancelled: the engine cannot be
 * stopped half-way, so what it did must be recorded (the settings, the copy of what was applied,
 * the boot hook). Edits of the configuration and the settings are serialized too (`edits`), so
 * that an edit never starts from values another edit is about to replace.
 */
class Droplet(context: Context) {
    val engine = Engine(context)
    val library = FontLibrary(context, engine)
    val configs = ConfigRepository(context)
    val settings = Settings(context)
    val shizuku = ShizukuPrivilege(context)
    val selector = PrivilegeSelector(shizuku, RootPrivilege())
    val operations = Mutex()
    val edits = Mutex()
    private val initialization = Mutex()
    private var initialized = false

    init {
        // A configuration of an earlier version, which had no font selection, counts as edited
        // by hand, so that choosing a font never discards rules the user wrote. Decided before
        // anything else can write the settings.
        if (!settings.preferences.contains(Settings.CUSTOMIZED)) settings.update { it.copy(customized = configs.file.exists()) }
    }

    /**
     * The outcome of an application: the engine report with the log, and the boot hook if it was
     * installed or removed, or why that failed (`hookFailure`).
     */
    data class Applied(val report: ApplyReport, val log: List<LogLine>, val hook: BootHook?, val hookFailure: String?)

    /**
     * Loads the library and the configuration, creating the recommended configuration on first
     * use (or when the stored one cannot be read, see `ConfigRepository.load`). Once it has
     * succeeded it does nothing; after a failure the next call tries again.
     */
    suspend fun initialize() = initialization.withLock {
        if (initialized) return@withLock
        // A bundled font replaced by a new release of itself has a new id: the configuration and
        // the names the user wrote follow it, instead of naming a font the library no longer has.
        // The copy applied last is left as it is: the engine finds its installed copy by the id.
        // The library stores its new list only after the configuration was stored, so that an
        // attempt that fails or a process that dies in between finds the same ids again; every
        // step until then gives the same result when it is repeated.
        val renewed = library.load()
        if (renewed.isNotEmpty()) settings.update { values -> values.copy(names = values.names.mapKeys { (id, _) -> renewed[id] ?: id }) }
        val stored = configs.load()
        if (stored == null) {
            configs.save(recommended())
            settings.update { it.copy(customized = false) }
        } else {
            // Written only when the library, a renewed font or the names changed it, not at every start.
            val synchronized = ConfigRepository.name(ConfigRepository.synchronize(stored.replaceFonts(renewed), library.fonts.value), settings.values.value.names)
            if (synchronized != stored) configs.save(synchronized)
        }
        if (renewed.isNotEmpty()) library.store()
        initialized = true
    }

    /** The recommended configuration (the behavior of TypeFace Magic) with the bundled fonts. */
    suspend fun recommended(): Config = compose(Selection.recommended(library.fonts.value), null)

    /**
     * The configuration the recommended rules make of `selection`. Components, restart targets
     * and the other options are taken from `base` when there is one. Fonts are named as the
     * user named them, or else as the recommended configuration names them.
     */
    suspend fun compose(selection: Selection, base: Config?): Config {
        val names = settings.values.value.names
        val fonts = ConfigRepository.synchronize(base ?: Config(), library.fonts.value).let { config ->
            config.copy(fonts = config.fonts.map { it.copy(rename = names[it.id]) })
        }
        val preset = engine.preset(selection.preset(fonts)).value
        val composed = if (base == null) preset else preset.copy(
            components = base.components,
            restart = base.restart,
            guardSeconds = base.guardSeconds,
            allowUnknownVersions = base.allowUnknownVersions,
        )
        return ConfigRepository.synchronize(composed, library.fonts.value).let { config ->
            config.copy(fonts = config.fonts.map { entry -> entry.copy(rename = preset.font(entry.id)?.rename ?: names[entry.id]) })
        }
    }

    /** Sets the family name written into a font, or `null` for the name the configuration gives it. */
    suspend fun rename(id: String, name: String?) = edits.withLock {
        settings.update { it.copy(names = if (name == null) it.names - id else it.names + (id to name)) }
        configs.update { config ->
            if (settings.values.value.customized) {
                config.copy(fonts = config.fonts.map { if (it.id == id) it.copy(rename = name) else it })
            } else {
                compose(Selection.of(config, library.fonts.value), config)
            }
        }
    }

    fun selection(): Selection = configs.config.value?.let { Selection.of(it, library.fonts.value) } ?: Selection()

    /** Puts `font` (or nothing) into `slot`. */
    suspend fun select(slot: Slot, font: String?) = edits.withLock {
        configs.update { config ->
            val fonts = library.fonts.value
            val selection = Selection.of(config, fonts).with(slot, font)
            if (settings.values.value.customized) selection.applyTo(config, fonts) else compose(selection, config)
        }
    }

    /** Edits roles and rules by hand: from now on, choosing fonts only changes the faces of the roles. */
    suspend fun customize(transform: (Config) -> Config) = edits.withLock {
        settings.update { it.copy(customized = true) }
        configs.update { transform(it) }
    }

    /** Changes options that do not touch roles and rules. */
    suspend fun configure(transform: (Config) -> Config) = edits.withLock { configs.update { transform(it) } }

    /** Returns to the recommended configuration with the bundled fonts. */
    suspend fun reset() = edits.withLock {
        configs.save(recommended())
        settings.update { it.copy(customized = false) }
    }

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

    suspend fun privilege(): Privilege = selectPrivilege().privilege ?: throw PrivilegeException("no privilege can run the engine as root")

    /** The state of the system, read with `privilege` that the caller already selected. */
    suspend fun status(privilege: Privilege): EngineResult<StatusReport> = engine.status(privilege)

    /** The font families of the system documents, read with `privilege` that the caller already selected. */
    suspend fun families(privilege: Privilege): EngineResult<List<FamilyInfo>> = engine.families(privilege)

    /**
     * Applies the stored configuration, with `privilege` or else the privilege selected now.
     * With `boot`, the configuration applied last is applied again instead, as the boot hook
     * does: changes the user has not applied yet stay unapplied (where an earlier version kept no
     * copy, the stored one is applied and kept from then on); and the engine refuses if its
     * guard tripped. The copy is kept as soon as the engine has applied it. Then the boot
     * hook is installed (with a fresh copy of the engine) or removed, as the settings say; a
     * failure of that does not undo the application, and is reported with it.
     */
    suspend fun apply(boot: Boolean, privilege: Privilege? = null): Applied = operations.withLock {
        initialize()
        val stored = configs.config.value ?: throw EngineException("config", "there is no configuration", emptyList())
        val kept = if (boot) configs.loadApplied() else null
        val config = kept ?: stored
        // The sources of the bundled fonts move with every update of the application.
        val applying = ConfigRepository.relocate(config, library.fonts.value)
        val runner = privilege ?: privilege()
        withContext(NonCancellable) {
            val result = engine.apply(runner, applying, boot)
            // Kept before anything else, so that a process that dies later never applies an
            // earlier copy after the next boot. A boot keeps the copy only when there was none
            // (an earlier version kept none): it applied the copy otherwise.
            if (kept == null) {
                try {
                    configs.saveApplied(applying)
                } catch (error: IOException) {
                    throw IOException("the fonts were applied, but the copy that is applied again after a boot could not be kept: ${error.message}", error)
                }
            }
            if (!boot) {
                // The digest of the configuration as stored, which the screens compare with: the
                // one applied differs only in the sources of the fonts. A boot applies what was
                // applied before, which changes nothing the screens compare.
                settings.update { it.copy(applied = true, appliedDigest = config.digest()) }
            }
            var hook: BootHook? = null
            var hookLog: List<LogLine> = emptyList()
            var hookFailure: String? = null
            try {
                val synchronized = synchronizeHook(runner)
                hook = synchronized.value
                hookLog = synchronized.log
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                hookFailure = error.message ?: error.toString()
                hookLog = (error as? EngineException)?.log.orEmpty()
            }
            Applied(result.value, result.log + hookLog, hook, hookFailure)
        }
    }

    /** Installs or removes the boot hook as the settings say. */
    suspend fun synchronizeHook(privilege: Privilege): EngineResult<BootHook> =
        if (settings.values.value.bootHook) engine.installHook(privilege) else engine.removeHook(privilege)

    suspend fun setBootHook(enabled: Boolean): EngineResult<BootHook> = operations.withLock {
        settings.update { it.copy(bootHook = enabled) }
        val privilege = privilege()
        withContext(NonCancellable) { synchronizeHook(privilege) }
    }

    /**
     * Applies the configuration after a boot, unless it is applied already (by the boot hook)
     * or the user has restored the original fonts. Returns `null` when nothing had to be done.
     * The privilege is selected once, for the reading and the application.
     */
    suspend fun applyAfterBoot(): Applied? {
        if (!settings.values.value.applied) return null
        val privilege = privilege()
        if (status(privilege).value.applied) return null
        return apply(boot = true, privilege = privilege)
    }

    /**
     * Restores the original fonts. The engine forgets the saved configuration first, so even
     * when a later step fails, the fonts are not applied again after the next boot.
     */
    suspend fun revert(): EngineResult<RevertReport> = operations.withLock {
        val privilege = privilege()
        withContext(NonCancellable) {
            try {
                engine.revert(privilege)
            } finally {
                settings.update { it.copy(applied = false, appliedDigest = null) }
            }
        }
    }

    suspend fun softRestart(): EngineResult<SoftRestartReport> = operations.withLock {
        val privilege = privilege()
        val seconds = configs.config.value?.guardSeconds ?: Config().guardSeconds
        withContext(NonCancellable) { engine.softRestart(privilege, seconds) }
    }

    /** Imports a font into the library; `known` tells that the library had it already. */
    data class Imported(val font: LibraryFont, val known: Boolean)

    /**
     * Imports the font of `uri` into the library. The library is loaded first: an import into a
     * library not loaded yet would store a list without the fonts imported before.
     */
    suspend fun importFont(uri: Uri, name: String): Imported {
        initialize()
        val before = library.fonts.value.map { it.id }.toSet()
        val font = library.import(uri, name)
        edits.withLock { configs.update { ConfigRepository.synchronize(it, library.fonts.value) } }
        return Imported(font, font.id in before)
    }

    /** Removes an imported font that no role uses; a font a role uses is refused. */
    suspend fun removeFont(id: String) {
        initialize()
        edits.withLock {
            val config = configs.config.value ?: throw IllegalStateException("there is no configuration")
            if (config.roles.any { role -> role.faces.any { it.font == id } }) throw IllegalStateException("a role uses the font")
            library.remove(id)
            configs.update { ConfigRepository.synchronize(it, library.fonts.value) }
        }
    }
}
