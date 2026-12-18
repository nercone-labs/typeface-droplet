# The engine

## Applying a configuration

`typeface-droplet apply` applies the configuration being edited (`draft.json`, see "The workspace") and
runs these steps, under the lock of the store (`Engine::begin` takes it once per command):

1. **Root and capabilities.** The engine must run as uid 0 with every capability in
   `RootAccess::CAPABILITIES`. Running as uid 0 does not imply them: Magisk's "Restrict" policy
   and KernelSU's App Profile drop them. The list is the capabilities actually used, not "all of
   them", so that a root manager that drops unrelated ones still works:
   - `CHOWN` (copies in skeletons keep the owners of the originals),
   - `DAC_READ_SEARCH` (fonts and configurations are read from the application's directory),
   - `KILL` (processes of other users are restarted),
   - `SYS_PTRACE` (`/proc` is mounted with `hidepid`, and shows init only with it),
   - `SYS_ADMIN` (mounts and namespaces),
   - `SYS_CHROOT` (`setns` into init's mount namespace asks for it besides `SYS_ADMIN`; without
     it, KernelSU's per-capability grants gave a bare "Operation not permitted").

   A missing capability is the error kind `restricted`, which the application explains.
2. **The cgroup of the application is left.** Android keeps a cgroup for every application
   process (`/apps/uid_<uid>/pid_<pid>` of the unified hierarchy), freezes it while the
   application is cached and ends every process in it with the application. The `su` of KernelSU
   and APatch raises the calling process itself, so the engine and everything it starts stayed in
   that group; Magisk's `su` starts the root process from its daemon, outside it. An engine run as
   root moves itself into the root groups first (`ControlGroup` of `crates/android`), so that the
   guard is not frozen or ended with the application, and a command holding the lock of the store
   is not frozen either. Running the operations as expedited work or in a foreground service was
   set aside: it keeps the application running, but neither stops the system from ending it.
3. **Init's mount namespace.** Every process started from zygote descends from it, so every mount
   is made there (`InitNamespace::enter`).
4. **Plan.** `FontPlan` finds, for each role, the installed fonts it needs, reads the original
   documents (with the generated ones detached inside a private copy of the namespace, which
   affects no other process; `SystemDocument::originals` always returns to init's namespace, also
   when isolating fails) and generates new documents in `documents/`.
5. **Fonts.** `FontStore` installs each font the plan uses (copying it, and writing a new family
   name into it when asked) and `FontDirectory` adds it to the read-only system font directories
   with a tmpfs skeleton: a tmpfs holding bind-mount placeholders for every original file, onto
   which the originals and the installed fonts are bound.
6. **Mount.** The generated documents are bind-mounted over the system's and remounted read-only.
7. **Guard.** A guard process is started (below).
8. **Reload.** The font service is asked to reload. It reloads only fonts verified with fs-verity;
   when it ignores the request, the result is `Ignored` and a soft restart is needed.
9. **Components and processes.** The components of the configuration are disabled (the
   downloadable fonts of Google Play services, by default) and the processes of the configuration
   are restarted (`ProcessRestart`).

Every write of the state, the configuration, the generated documents and the boot scripts goes
through `DurableFile`: the new content is written to a temporary file, synced, renamed over the old
one, and the directory is synced. A rename alone may leave an empty file on f2fs after a power
loss. A failed directory sync after a successful rename is ignored, because the rename is done.

### When something fails half-way

- **A mount that fails half-way is undone.** When binding one document fails after another was
  mounted, the documents are detached again (`Engine::roll_back`), as they are when the guard
  fails to start. The rollback also stops a guard that was started but could not be recorded, and
  logs a failure to save the state instead of reporting it in place of the failure that led there.
- **A configuration still watched is not left without its guard.** `apply` stops the guard of the
  configuration applied before. When the new one then fails before it is mounted (a font that no
  longer matches its id, a document that cannot be generated), the earlier one is detached when it
  was still watched, so that nothing stays mounted with nothing to undo it.
- **Stacked generated documents are detached topmost first**, at most
  `InitNamespace::MAX_STACKED` times, so that a mount that cannot be removed ends the loop with an
  error instead of spinning.
- **A damaged installed copy is installed again.** A copy in `fonts/` that no longer reads as a
  font is copied again from its source, with a warning. The new copy replaces it by its rename, and
  the damaged one is removed only when the new copy has another name (another format): removing it
  first lost it also when the source could not be read. Fonts mounted from the damaged copy keep
  it until the next boot.
- **A leftover placeholder is reused.** If an engine stopped between creating a placeholder in a
  skeleton and binding the font onto it, the empty placeholder used to hide the font until the
  next boot. `FontDirectory::add` now binds onto an empty regular file with nothing mounted on it,
  and removes only placeholders it created itself when binding fails. Recreating the skeleton was
  set aside: it changes mounts that running processes may hold.
- **The staging directory under `/dev` is removed** when mounting the tmpfs on it fails.

## The guard

A configuration that breaks the system (a font that crashes the text stack) must never keep the
device in a boot loop. The guard is a process that watches the system after every change and at
every boot, and removes the generated documents when it sees a crash.

- It watches system_server for the configured time (`guard` seconds of the configuration, off, 30,
  60, 120 or 300 in the application; up to 3600 by hand), the starts of zygote and the restarts of
  the system interface (`Watch`).
- **The starts of zygote are counted by name.** A device with a 64-bit and a 32-bit zygote starts
  both and restarts both when either crashes; adding their processes up tripped the guard after one
  crash instead of `Guard::MAX_ZYGOTE_STARTS`.
- **One scan of `/proc` per poll.** The guard listed `/proc` once for each process it looked for,
  three times every 100 ms during a boot; it now lists once (`Guard::single_server`).
- **A tripped guard is recorded before the font service reloads.** The reload can take up to the
  timeout of a command; an application that took the lock in between still saw the guard watching,
  stopped it and applied the configuration that had just failed again.
- **A failed reload trips the guard only if system_server really changed**: one was known before
  the reload and a different one runs after it. Before, a reload with no system_server known
  counted any system_server found afterwards as a crash.
- **The guard and the cleanup daemon get a session of their own.** `Daemon::spawn` made the child
  the leader of a process group, and `setsid` refuses a process-group leader, so the guard stayed
  in the session of the `su`, the Shizuku service or the boot script that started it. The child
  now calls `setsid` itself before `exec`; a failure of `setsid` is a failure to start it.
- **A tripped guard is respected** at boot (`ApplyMode::Boot`, `EarlyBoot`): the fonts are not
  applied again until the user applies them by hand (`Manual`), which clears it.
- **A soft restart records the stopped guard at once.** `soft-restart` used to stop the guard and
  ask zygote to restart before saving the state; the restart ends the caller's framework. The
  state is saved before zygote restarts, and a guard that does not start leaves the restart
  unwatched (with a warning) instead of failing after zygote was told to restart.

## The boot hook

`hook install` copies the engine to `bin/typeface-droplet` and writes two scripts for every
installed root manager. `apply` and `settings set boot-hook` install or remove the hook as the
settings say, so the application never runs `hook` itself.

- **The early script** (`post-fs-data.d` or `post-mount.d`) runs `typeface-droplet boot`, which
  applies the saved configuration before zygote starts (`ApplyMode::EarlyBoot`: there is no font
  service to reload and no component or process to change; the framework reads the documents when
  it starts). Magisk runs `post-fs-data.d` before it mounts its modules; KernelSU and APatch also run
  `post-mount.d`, after they mount theirs, which is used there so that a module's fonts are seen.
- **The service script** (`service.d`) starts `typeface-droplet service` in the background. It
  applies the configuration after the boot when the early script could not (`after-boot`), then
  sleeps on an inotify watch of `/data/system/packages.list` until the package manager rewrites
  it; when the application is gone it restores the device (`uninstall`). One service runs at a
  time: it holds an exclusive lock on `service.lock`, whose content is its process ID (`Service`).
  It ends when the application is uninstalled and when its script is removed. Installing the hook
  stops a service that runs an earlier copy of the engine and starts the new one at once, so it
  works without a reboot, and waits up to three seconds for it to hold its lock, so that the hook
  it reports shows the service.
- **The hook runs a copy in the store**, not the application's native library directory, whose
  path changes with every update of the application.
- **Two boot scripts cannot both apply.** `boot` checks "already applied in this boot" again under
  the lock, then applies with `Engine::apply_locked`. `apply_locked` exists because `flock` is per
  open file description: taking the lock a second time in the same process would deadlock. A
  re-entrant lock wrapper was set aside as state for no gain.
- **Directories the engine created are recorded** (`Journal`, `journal.json`). A root manager may
  lack `service.d` or `post-mount.d` until something uses it; the engine records such a directory
  before it creates it, so that a crash in between never leaves one the journal does not know, and
  removes it again at uninstall, only while it is empty (another module may have put scripts there
  since).
- The early script runs in Magisk's `post-fs-data` stage, which pauses the boot for at most 40
  seconds, with its scripts capped at 35 (Magisk's developer guide, "Boot Scripts"). Fonts are
  installed when they are applied by hand, so only a configuration whose installed fonts were removed
  copies fonts at boot, and may then race zygote.

### Why a service

Version 3.0 noticed an uninstalled application only at the next boot: the early script found no
installation directory of the package and started a `cleanup` process that waited for the package
manager. Until that boot, the generated documents stayed mounted and the components stayed
disabled, and an uninstall the user did not reboot after left the device changed for days. The
service notices within seconds. Polling the package manager was set aside for a sleep on inotify,
which costs nothing while nothing changes; a broadcast receiver in the application cannot work,
because an application receives nothing about its own removal. The early script still starts
`cleanup` when the package is gone at boot (the service may not have run: a reboot right after
the uninstall), and `cleanup` waits until the package manager confirms the removal. A directory
that cannot be read counts as holding the package (`PackageDirectories::contains`), so adopted
storage that is not mounted yet never makes the hook give up a configuration.

## Uninstalling

`uninstall` leaves the device as it was before TypeFace Droplet was used, in this order, under the
lock of the store:

1. The guard is stopped, the generated documents are detached from init's namespace and the font
   service reloads the originals.
2. The components disabled while the fonts were applied are enabled again. If one cannot be,
   nothing else is removed and the command fails: the state that records it stays, and the next
   attempt (or the next boot) tries again.
3. The processes of the configuration are restarted, so that they show the original fonts.
4. The boot scripts are removed, then the directories the journal recorded, then the service is
   ended (unless it is the process running `uninstall`).
5. The store is removed. The log stops writing to its file first, keeping its lines for the
   report: writing a line after the removal would create the store again.

**The skeletons stay until the next boot.** `uninstall` detaches the generated documents but
not the tmpfs skeletons over the font directories (`FontDirectory`, mount source
`typeface-droplet`) or the fonts bound into them. Files are only ever added to a skeleton because
processes load fonts lazily by path (see "Applying a configuration" and `skeleton.rs`), and a process the restarts did not
reach may still hold a configuration that names an added font. Detaching the skeleton would make
such a lookup fail; keeping it costs only memory (a tmpfs of empty placeholders) and keeps the
bound fonts open after the store is removed. Nothing of it is persistent, and the next boot does
not make it again, so the device is as before at the next boot. Detaching the skeletons at
`uninstall` was set aside for that reason; the user's guide says that the mount stays until the
next reboot.

Removing the store before the components were enabled was set aside: a failure would then lose
the only record of what to enable. The command is idempotent: a store that is already gone leaves
only the boot scripts to remove.

### The cleanup script

While the engine keeps a store, the device must be restored after the application is uninstalled,
also without the boot hook (turned off, or never installed: reading the workspace makes the store).
Android runs nothing of an application when it is removed, so something of the engine's must
outlive it: `service.d/typeface-droplet-cleanup.sh` (`BootHook::CLEANUP_FILE_NAME`), which runs the
store's copy of the engine with `cleanup` in the background at the `service` stage. `cleanup` waits
until the system has started, asks the package manager whether the application is installed, and
uninstalls when it is not; otherwise it does nothing.

- **Installed after every command** (`Engine::ensure_cleanup`, called by the command line once the
  command ran, as root): when the store exists and neither the early script of the boot hook nor
  the cleanup script is installed. One check after every command covers every command that makes
  the store, including those added later. While another engine process holds the lock of the store,
  nothing is done: that process's command checks when it ends.
- **The early script makes it unnecessary** (`boot` restores the device at the next boot as well):
  installing the hook removes the cleanup script, and removing the hook brings it back at the end of
  the command. `uninstall` removes it with the boot scripts.
- **It is not the boot hook**: `BootHook::scripts` does not list it, and `BootHook::cleanup` tells
  whether it is installed.
- **A user who deletes it** gets it back after the next command: **Uninstall** is the way to remove
  everything.
- **It names the version of the engine** (`# Engine version …`). A script of another version is
  replaced, with the store's copy of the engine, after the next command of the new version: the
  copy that runs `cleanup` must read what the running version wrote. Until the new version runs a
  command, it has written nothing either.
- **The lock is checked after it is taken**: an `uninstall` that held it may have removed the store
  with the locked file in it (the file then has no links), and installing then would make the store
  again after the uninstall.
- **Not under a restricted root**: nothing could be installed, and every command would warn.
- **`cleanup` requires both the package directories and the package manager** to find the
  application gone, as the boot does: the cleanup script runs it at every boot, and one wrong
  answer of the package manager must not remove the user's configuration.

Rejected: keeping the workspace in the application's own directory so that Android removes it (the
boot hook and a shell must read the same copy as the application, see
[application.md](application.md)), and installing the cleanup only when the user turns the hook off
(the store is made before any hook exists).

## The workspace

The engine keeps what the user edits, so that the application, the boot hook and a shell share one
copy (see [application.md](application.md), "Why the engine keeps everything"). `Workspace` loads
and saves it under the lock of the store:

| File | Content |
| --- | --- |
| `draft.json` | The configuration being edited (`config.json` is the one applied last, which the boot applies) |
| `settings.json` | `Settings`: the boot hook, applying after a boot, whether roles and rules were edited by hand, the family names written into fonts, and the digest of the configuration applied last |
| `library.json`, `library/` | `FontLibrary`: the bundled fonts of the APK, read in place, and the imported fonts as `<sha256>.<format>` |

- **An edit never changes what a boot applies** until the user applies it: `draft.json` is apart
  from `config.json`.
- **A configuration that cannot be decoded is moved aside** (`draft.json.<time>.unreadable`) and
  the recommended one takes its place, instead of being overwritten: a newer version's rules written
  by hand are kept. A failure to read the file at all may be passing and is an error.
- **Settings that cannot be decoded are an error**, not the defaults: the defaults may apply fonts
  after a boot that the user turned off. Fields a newer version wrote are kept and written back.
- **An edit is refused only for a problem it brings.** `Workspace::edit` validates the configuration
  before and after; problems that were there before stay allowed, so that one of them never blocks
  every other edit.
- **Choosing fonts composes the recommended configuration**, until roles or rules are edited by
  hand (`customized`); from then on, choosing a font changes only the first face of each style of
  the roles named after the categories (`Selection::apply_to`).
- **Fonts are known by the SHA-256 of their bytes**, so the same file is never added twice. An import
  is copied and synced before it is renamed, so the index never names an empty file after a power
  loss; when `library.json` is damaged or missing, the imported fonts are found again from their
  files, whose content is checked against their names.
- **Bundled fonts of a new release keep the user's choices.** A new release of a bundled font has a
  new id. When the APK changed (`APKStamp`: path, size and time of change), its fonts are read again,
  and a font whose content changed under the same asset name is renewed: every use of the earlier id
  in the configuration and the names moves to the new one. The library is stored last, so a process
  that ends in between finds the same renewals at the next load, and every step gives the same
  result when it is repeated. `config.json` is not changed: the engine finds the installed copy by
  the earlier id, so the fonts applied before the update stay applied after a boot, and the digest
  shows the new release as a change not applied yet.

## The parsing crates

### `sfnt`

- **Tags** are one to four printable ASCII characters padded with trailing spaces only
  (`Tag::is_valid`); `" "`, `" abc"` and `"a bc"` are refused.
- **Name records are decoded by their platform and encoding** (`NameEncoding::of`): every
  Unicode-platform encoding and Windows encodings 0, 1 and 10 are UTF-16BE, so a family name outside
  the Basic Multilingual Plane is written as a surrogate pair and the Windows records are kept.
  They were handled as UCS-2, which dropped those records on rename. Mac Roman is used only for
  the Mac languages that use it; Icelandic, Turkish, Croatian and Romanian (15, 17, 18, 37) use
  variants and are left as unknown encodings, as are Windows encodings 2 and 6.
- **The strings of a name table are capped in total** (`NameTable::MAX_STRING_BYTES`, 16 MiB).
  Records may share storage, so a few kilobytes of table could expand to gigabytes of copies; the
  cap is on the total because the blowup comes from many records sharing one range.
- **An `fvar` axis whose minimum, default and maximum are not in order is pinned to its default**,
  as FreeType does (`ttgxvar.c`). Refusing the font refused fonts Android loads.
- **A table of an unknown major version is treated as missing**, as the specification says, while
  a malformed table of a known version is still an error.
- **A face is never rebuilt without tables**: the rebuilder checks the count before it writes, and
  `TableDirectory::to_bytes` returns an error instead of panicking.

### `fontxml`

- Documents are edited losslessly: every element kept is copied byte for byte, with comments and
  formatting, so that a generated document differs from the original only where it must.
- **Nesting is bounded** (`XMLNode::MAX_DEPTH`, 256). The parser keeps its own stack, but the tree
  is dropped recursively, and a deeply nested document overflowed the stack of the engine.
- **An axis `stylevalue` is read as Android reads it**: `Float.parseFloat` trims characters up to
  U+0020 first.

### `mount`

- **`mountinfo` is read as bytes** and paths are `OsString`: one mount point that is not UTF-8
  made the whole table unreadable. `/proc/thread-self/mountinfo` is read, with
  `/proc/self/mountinfo` as the fallback, because the namespace is per thread.
- Malformed lines are left out rather than failing the table.

## Known limitations

These were found in reviews and are plausible, but need a device with root to reproduce and a
larger change to fix safely:

- `apply` may report success when system_server crashes while it is still disabling components
  or restarting processes: the guard removes the documents and records the trip only after
  `apply` released the lock. The next reading of the status shows the true state.
- If saving the state or the configuration fails after the font service reloaded, `apply`
  reports a failure while the new documents stay mounted and guarded, and the boot hook keeps the
  configuration applied before.
- `roll_back` after a failed detach still records that nothing is applied; the failure is logged.
- If remounting a document read-only fails after the bind, the bind stays writable.
- A damaged `state.json` is moved aside, and the components it recorded as disabled are then not
  enabled again automatically.
- `status` run without root fails at reading the state, because `/data/adb` is not readable;
  changing that changes what the command reports.
- The tmpfs of a skeleton is mounted without `noexec`; it holds only bind-mount targets.
- Directories of boot scripts that version 3.0 created were not recorded, so `uninstall` leaves
  them (empty). Only the directories this version creates are removed.
- The service reports `null` in the hook when it has not taken its lock within three seconds of
  its start, for example on a very slow device; it still runs, and the next reading shows it.
