# The application

## Structure

The application is the interface of the engine: it shows what the engine reports and runs the
engine for every change. It keeps no configuration, library or settings of the engine's; the
engine keeps them in its store (see [engine.md](engine.md), "The workspace").

| Package | What it holds |
| --- | --- |
| `Droplet`, `DropletApplication` | The operations the screens and the workers share, run through the engine, and the one instance of them per process; `workspace` is the last workspace the engine reported |
| `config` | The few choices of the application itself (`Settings`: the privilege, a declined permission, whether notifications were asked for), the slots of the three kinds of text (`Selection`), the hand-over of an earlier version's files (`Migration`), durable writes (`DurableFile`) |
| `library` | A font of the library as the engine reports it (`LibraryFont`) and the files the previews read (`FontPreviews`) |
| `engine` | Running the engine (`Engine`, one method per command) and the models of what it prints (`EngineModels`); `EngineProtocol` is shared |
| `privilege` | Running as root through `su` or Shizuku/Sui (shared) |
| `boot` | `BootReceiver`, `ApplyWorker` (after a boot) and `HookWorker` (after an update) |
| `ui` | The screens, the view model (`AppViewModel`), `Notices`, `Labels`, `Savers`; `Frame`, `Widgets` and `Privileges` are shared |

### Why the engine keeps everything

The application kept the configuration, the library, the settings and the copy applied last, and
handed the engine a configuration file for each command. The same decisions were made twice: the
application matched patterns (a port of `pattern.rs`), computed the digest of a configuration,
renewed bundled fonts and composed the recommended configuration, and every one of these had to
agree with the engine. Every operation can now be run from a shell (see
[docs/cli.md](../docs/cli.md)), and the boot hook, the worker after a boot and the screens read one
set of files. Keeping the files in the application and passing them on each command was set aside:
a shell could not reach them, and two copies (the application's and the engine's) can disagree
after a failure in between.

The cost is that reading anything needs root. Without a privilege, the screens show the version of
the engine (which needs none) and what is missing; they show no library or configuration.

## The screens

The layout follows that of Replay Integrity, so that both behave alike.

- **Four destinations**: Home, Fonts, Customize and Settings, in a bar at the bottom of a narrow
  window or a rail at its side from 600 dp (`DropletApp.RAIL_WIDTH`). The content is centred at a
  readable width (`Widgets.CONTENT_WIDTH`); from 840 dp (`Widgets.TWO_COLUMNS`) the home screen
  puts the preview beside the verdict and the fonts screen puts the three categories side by side.
  The window size is read from `LocalWindowInfo`; the adaptive library was not added, because
  every dependency must be verified and two widths do not need it.
- **Settings is a list of pages** (`SettingsScreen.Page`): Privilege, At boot, Applying,
  Components, Advanced and About, each listed with a summary of its values. One long page let a
  stray scroll change the guard or the restart targets. Navigation is plain state in `DropletApp`
  (a destination and an optional page, saved across configuration changes) with `BackHandler`:
  Back leaves a page, then returns to Home. `navigation-compose` was not added, for the same
  reason as above. The pages of the application come first; Privilege and About, which every
  application of the kind has, come last.
- **The details on the home screen open the page they are about**: the privilege, the boot, the
  guard and the disabled components.
- **A choice of several values is a list item that opens a dialog** (`Widgets.ChoiceItem`), with
  the meaning of each option. The guard duration was a slider from 0 to 300 seconds, hard to set
  precisely and with no room to say what "off" means; it is a choice of off, 30, 60, 120 and 300
  seconds, and a value set otherwise (by an earlier version, or in `config.json`, up to 3600) is
  offered as well, so opening the dialog never changes it. Lists of packages and components are
  edited in a dialog (`Widgets.StringListItem`). The editors of roles and rules keep segmented
  buttons for choices of two or three short values.
- **The notices are the same on every screen** (`Notices`): the outcome of the last operation
  (with its log), and **Changes not applied yet** with **Apply now**.
- **The engine log belongs to the frame**: any notice can open it, with the time of each line.
- **The status card** (`Widgets.Hero`) carries the rounded hexagon of the application icon,
  coloured by the state: primary when it is as wanted, the error colour when it needs the user, a
  neutral outline while it is unknown.
- **Dialogs keep their drafts across rotation**: the Customize tab, the open editor and the drafts
  of the role, rule and assign dialogs are saved (`Savers`, a small generic JSON saver).

### Changes not applied yet

The engine reports `pending` in the workspace: whether the configuration being edited differs, by
`Config::digest`, from the one recorded when it was last applied. The application only shows it.
The digest covers what applying changes: the fonts the roles use (by id, face index and family
name), the roles, the rules and the options. It leaves out where a font file is, because an update
of the application moves the bundled fonts inside its new APK without changing them, and fonts no
role uses, which the engine does not install: importing a font must not ask to apply again. The
notice is shown only while the system shows applied fonts.

## Editing

- **Every edit is one engine command** (`Engine.select`, `addRule`, `moveRule`, …), named by value
  rather than by an index into a list that may have changed since it was shown: a rule by its JSON,
  a role by its name, a component by its name. The engine refuses an edit that brings a new problem
  into the configuration, and returns the workspace after it, which the screens show.
- **Edits are serialized** (`Droplet.edits`), so that their reports reach the screens in the order
  the engine made them.
- **Fonts are imported through the cache directory.** The engine reads files, not content URIs:
  the application copies the chosen file into `cacheDir/imports`, runs `library import` on it and
  deletes the copy.
- **Previews read the fonts directly.** Bundled fonts are read from the application's assets.
  An imported font is in the store, which only root reads, so the engine copies it into
  `cacheDir/previews` (`library export`), owned and labeled as that directory; copies of fonts the
  library no longer has are deleted (`FontPreviews.retain`).

## The files of an earlier version

Version 3.0 and earlier kept the configuration (`config.json`, `applied-config.json`), the library
(`library.json`, `fonts/`) and the settings (shared preferences) in the application. `Migration`
hands them to the engine: `prepare` writes the settings into `legacy-settings.json` beside the other
files, the engine takes everything over (`migrate <files directory>`), and `finish` deletes the
files and the keys only after the engine reported success. A process that ends in between finds
the same files at the next start and hands them over again; the engine takes nothing over once its
store has a workspace, which `draft.json` marks.

- **It runs before anything reads the workspace.** Any reading creates the recommended
  configuration, after which the engine takes nothing over, so `Droplet.state` and every operation
  migrate first, under `NonCancellable`. `uninstall` does not migrate: it removes the store.
- **After an update, it runs without the user.** `MY_PACKAGE_REPLACED` enqueues `HookWorker`, which
  migrates, then installs the boot hook again so that it runs the new engine.
- **"Customized" is kept.** An earlier version that never stored the key had hand-edited roles
  exactly when it had a `config.json`, so that is the default.
- **The copy applied last moves to the engine's digest.** When the earlier version recorded that
  fonts were applied and the store has a `config.json`, its digest becomes the one recorded, so no
  notice asks to apply again what is applied.

## Operations and failures

- **An operation that started the engine runs to its end.** When the screen's view model was
  cancelled mid-apply (the user left), the engine finished anyway, but its report was lost. The
  engine now records everything itself (the digest, the copy applied last, the boot hook), and
  the operations still run to their end (`NonCancellable` once started) so that what it reports
  reaches the screens. The caller still sees the cancellation, which is not reported as a failure.
- **A status that cannot be read is a state of its own** (`HomeScreen.Condition.UNREADABLE`):
  the verdict says the system could not be read and offers **Check again**; the engine log of the
  failed reading becomes the log, and the outcome of the operation before stays. A reading refused
  for a restricted root also becomes the outcome, so that the frame's dialog explains how to grant
  full root. Before, a failed reading showed "Checking the system" for ever.
- **A workspace that cannot be read is the outcome of the check**, and **Check again** tries
  again; the home screen shows that there is no configuration rather than "Getting ready".
- **After a failed operation the system is read again**, because it can fail half-way. Checking
  and importing change nothing and are not followed by a reading.
- **The families of the system load apart from the operations** (`AppViewModel.loadFamilies`),
  whenever the System tab needs them and root is available; a failure is shown with **Try again**.
  They were an operation, which is refused while another runs, so the tab could spin for ever.
- **One privilege probe per check**, and one per boot.
- **A failure's log belongs to that failure**, not to an older operation.
- **Engine responses are decoded off the main thread**; the families can be hundreds of kilobytes.
- **A command that timed out does not hang the application** (`ProcessRunner`, shared): the
  process is killed, and output a child still holds open is read for a bounded time, then closed.
- **The engine's own messages** say what `su` printed when the engine printed no result, and an
  unexpected result is an engine error with its log rather than a crash.
- **The notification permission is asked for once**, after the first application
  (`Settings.notificationsAsked`).

## Uninstalling from the application

**About → Uninstall** asks first, runs `uninstall` (the engine restores the device and removes its
store, the boot scripts and their service), then asks the system to remove the application
(`ACTION_DELETE`, which needs `REQUEST_DELETE_PACKAGES` from target SDK 28). The engine runs first
because nothing of the application runs once it is removed. If the user declines the system's
dialog, the application stays without a store; it starts over with the bundled fonts, as after a
first installation. Uninstalling the package silently (`PackageInstaller.uninstall`) was set aside:
it needs a privileged permission, and the system's own confirmation is what the user expects.

## Background work

- **After a boot**, `BootReceiver` enqueues `ApplyWorker`, which runs `after-boot`. The engine
  decides: it applies what was applied last only when it is not shown, something was applied, and
  the user asked for it, and reports which. The worker always runs, because the choice is in the
  engine's settings, which the receiver cannot read without root; without a privilege it ends
  quietly, so a user without root is not notified at every boot. It waits for the Shizuku binder
  only when Shizuku may start: `su` users with an idle Shizuku would otherwise wait up to two
  minutes at every boot.
- **After an update**, `HookWorker` hands over the files of an earlier version and installs the
  boot hook again, so that the boot scripts and their service run the new engine. It is retried up
  to three times.
- **One instance of the settings per process.** `Settings.update` is synchronized, because a
  worker writes from another thread than the screens.
- **Nothing moves to a new device.** `allowBackup="false"` does not stop a transfer from device to
  device on Android 12 and later; such a transfer once brought a record of applied fonts over, and
  the new device's boot worker applied fonts there without being asked. The data extraction rules
  (`res/xml/data_extraction_rules.xml`) exclude every domain from backup and transfer; the store of
  the engine is outside the application and never backed up.
