# The application

## Structure

| Package | What it holds |
| --- | --- |
| `Droplet`, `DropletApplication` | The application's operations (`initialize`, `status`, `apply`, `revert`, `softRestart`, the boot hook, edits) and the one instance of them per process |
| `config` | The configuration (`ConfigRepository`), the settings (`Settings`), the three kinds of text (`Selection`), durable writes (`DurableFile`) |
| `library` | The font library (`FontLibrary`): bundled and imported fonts |
| `engine` | Running the engine (`Engine`) and the models of what it prints (`EngineModels`, with `Pattern` and `Matcher`); `EngineProtocol` is shared |
| `privilege` | Running as root through `su` or Shizuku/Sui (shared) |
| `boot` | `BootReceiver` and `ApplyWorker`, which applies again after a boot |
| `ui` | The screens, the view model (`AppViewModel`), `Notices`, `Labels`, `Savers`; `Frame`, `Widgets` and `Privileges` are shared |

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

The notice compares `Config.digest` of the configuration with the digest recorded when it was last
applied (`Settings.appliedDigest`). The digest covers what applying changes: the fonts the roles
use (by id, face index and family name), the roles, the rules and the options. It leaves out
where a font file is, because an update of the application moves the bundled fonts inside its new
APK without changing them, and fonts no role uses, which the engine does not install: importing a
font must not ask to apply again.

The notice is shown only while the system shows applied fonts: after a restoration, or when the
guard removed them, there is nothing applied to differ from. The digest recorded is that of the
configuration as stored, not of the copy handed to the engine. An installation applied by a
version that kept no digest shows no notice until it is applied again. Comparing with the
engine's `config.json` was set aside: it needs root and a reading for every edit, and it holds the
locations of the fonts, which change with every update.

## The configuration

- **`config.json` of the application** holds the fonts, roles, rules and options. It is decoded
  only when its format version is `Config.VERSION`. A file that cannot be decoded, or that is of
  another version, is moved aside to `config.json.<time>.unreadable` and the user is told, instead
  of being overwritten with the recommended configuration: a newer version's rules written by hand
  are kept, and fields this version does not know are never dropped by a rewrite. Only a file that
  cannot be decoded is moved: a failure to read the file at all may be passing, and fails the
  preparation (with **Check again**), as does a move that fails, so that nothing replaces a
  configuration that was not kept.
- **Unknown values are not coerced.** Replay Integrity reads its settings leniently; this
  application must not, because it would rewrite a newer configuration with values it does not
  know replaced.
- **Edits are serialized** (`Droplet.edits`, one lock). Two renames racing while the engine's
  `preset` runs left the settings and the configuration disagreeing, and a reset could interleave
  with a selection. A finer set of locks was set aside for simplicity. Removing a font checks
  whether a role uses it inside the same lock.
- **Rules are edited by value** (`Config.replaceRule`, `deleteRule`, `moveRule`), not by an index
  into a list that may have changed since it was shown. Lists are edited by the item added or
  removed, not by sending a whole new list built from the one shown.
- **Patterns are matched as the engine matches them.** `Pattern` in `EngineModels` is a port of
  the engine's `pattern.rs`, linear in time: the regular expression used before could take
  exponential time on a pattern typed by the user and freeze the System tab. `Matcher.matches` and
  `FamilyInfo.stem` agree with the engine, including that a family without fonts never matches.
- **Files are written durably** (`DurableFile`): the content is synced before it replaces the old
  file. A rename alone may leave an empty file on f2fs after a power loss, which once moved an empty
  configuration aside and lost every imported font of an empty library.
- **The files handed to the engine are each a file of their own** and are deleted afterwards; the
  configuration to apply is written to a temporary file that replaces the old one, so that the
  engine never reads a half-written file.

### The copy applied last

After a boot, the application applies again what was applied, from its copy of the configuration
the engine applied last (`ConfigRepository.loadApplied` and `saveApplied`, the file
`applied-config.json`, written only once the engine succeeded), as the boot hook applies the
engine's saved copy. It used to apply the stored configuration, with edits the user had not
applied yet. Where a version that kept no copy was installed before, the stored one is applied
after a boot once, and kept from then on.

- **The copy is kept as soon as the engine has applied it**, before the settings record the apply
  and before the boot hook is synchronized (which runs the engine again, for up to a minute).
  Keeping it last let a process killed during the boot hook step record the new apply in the
  settings while the copy still held the previous configuration, which the next boot applied again
  without notice.

- **A font the library lost is still handed to the engine.** The copy was trimmed to the current
  library, so the engine refused a role naming an unknown font and the fonts were not applied after
  a boot once the user removed a font. `ConfigRepository.relocate` updates the location of the fonts
  the library has and keeps the others; the engine finds its installed copy by id and never opens
  the old location.
- **A failure to keep the copy does not hide a successful apply.** It is told as "the fonts were
  applied, but the copy could not be kept"; the apply is then not recorded in the settings, so the
  home screen keeps offering it.

## The font library

- The library recognises a font by the SHA-256 of its bytes, so the same file is never added
  twice; importing tells its outcome, including that the font was there already.
- **An import copy is synced before it is renamed**, so the index never names an empty file after
  a power loss. A failed import leaves nothing behind. Its format is checked before the index names
  it.
- **The library is found again from its files.** Imported fonts are stored as
  `<sha256>.<format>`; when `library.json` is damaged or was never written, `load` finds them from
  their files (checking their hash), deletes a damaged file and a leftover temporary copy. The
  index is written only when it changed.
- **Removing a font stores the list first**, then deletes the file; a failed deletion is reported.
  The other order let a load find the font again.
- **A font can be imported while an operation runs.** A font picked while the system was being
  checked was ignored; imports now run beside the operations of the system (the top bar shows the
  operation, or "Importing"), after the library has loaded so that an early import cannot overwrite
  the list.
- The name of a chosen file is asked of its provider, which may be a slow cloud provider, off the
  main thread.

### Bundled fonts of a new release

A font is known by the SHA-256 of its bytes, so an update of the application that brings a new
release of a bundled font gives it a new id. The configuration kept naming the earlier id: the
library no longer had it, `ConfigRepository.synchronize` dropped its entry, and the roles named a
font that did not exist, which the engine refuses. `FontLibrary.load` now returns the bundled fonts
whose content changed under the same asset name, earlier id to new id (`FontLibrary.renewals`), and
`Droplet.initialize` changes every use of them in the configuration (`Config.replaceFonts`) and the
family names the user wrote (`Settings.names`) before it synchronizes. While there are renewals,
`load` does not store the new list; `initialize` stores it (`FontLibrary.store`) only after the
configuration was stored. A failure, or a process that ends in between, then finds the same
renewals at the next start, and every step gives the same result when it is repeated. Storing the
list at once and keeping the ids in memory was the first version: a process that ended in between
lost them, and the roles named a missing font until the user chose the fonts again. The copy applied last is not changed: the engine finds its installed
copy by the earlier id, so the fonts applied before the update are applied again after a boot, and
**Changes not applied yet** offers the new release.

Recognising the earlier fonts by their family name was set aside: an imported font may share it.
A library list that cannot be read gives no earlier ids, and then nothing is carried over.

## Operations and failures

- **An operation that started the engine runs to its end.** When the screen's view model was
  cancelled mid-apply (the user left), the engine finished anyway, but its success was not
  recorded: the digest, the copy applied last and the boot hook were skipped. `apply`, `revert`,
  `softRestart` and `setBootHook` finish their bookkeeping once the engine has started (they are
  `NonCancellable` from there); the caller still sees the cancellation, which is not reported as
  a failure. An application-wide scope was set aside: the engine cannot be stopped anyway.
- **A status that cannot be read is a state of its own** (`HomeScreen.Condition.UNREADABLE`):
  the verdict says the system could not be read and offers **Check again**; the engine log of the
  failed reading becomes the log, and the outcome of the operation before stays. A reading refused
  for a restricted root also becomes the outcome, so that the frame's dialog explains how to grant
  full root. Before, a failed reading showed "Checking the system" for ever.
- **A failed preparation does not leave "Getting ready" for ever.** If the library or the
  configuration cannot be loaded, the failure is the outcome and **Check again** tries again
  (`Droplet.initialize` does nothing once it has succeeded).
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

## Background work

- **After a boot**, `BootReceiver` enqueues `ApplyWorker`, which applies the copy applied last
  when the fonts are not active and the user asked for it. The whole job, the first privilege
  probe included, is inside its error handling, so a failure is notified. It waits for the
  Shizuku binder only when Shizuku may start: `su` users with an idle Shizuku would otherwise wait
  up to two minutes at every boot.
- **One instance of the settings per process.** `Settings.update` is synchronized, because the boot
  worker writes from another thread than the screens.
- **Nothing moves to a new device.** `allowBackup="false"` does not stop a transfer from device to
  device on Android 12 and later; such a transfer brought `applied` over, and the new device's boot
  worker applied fonts there without being asked. The data extraction rules
  (`res/xml/data_extraction_rules.xml`) exclude every domain from backup and transfer.
- `Droplet` is created in `Application.onCreate` and reads the shared preferences there, on the main
  thread, once per process. It is small, and moving it changes when the settings first exist for
  the boot receiver.
- A rename typed less than the debounce (0.6 s) before the application is closed is lost.
