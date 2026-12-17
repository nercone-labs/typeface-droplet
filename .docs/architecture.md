# Architecture

## An application and an engine

TypeFace Droplet is two programs:

- **The application** (Kotlin, Jetpack Compose, Material 3 Expressive) holds the font library and
  the configuration, shows the state of the system and runs the engine.
- **The engine** (Rust, `crates/typeface-droplet`) does everything that needs root: it installs
  fonts, generates the font configuration documents of the system, mounts them, reloads the font
  service and guards the system afterwards. It is packaged as `libtypeface-droplet.so` so that the
  package installer extracts it into the native library directory, the one place an application
  may execute its own files from (`useLegacyPackaging`, `extractNativeLibs`).

The application runs the engine as root through `su` of the root manager or through a Shizuku or
Sui user service (see [shared-code.md](shared-code.md), "The privilege"). The engine prints one
JSON line, `{"ok": …, "log": […], "result": …}` or an error with its `kind`; the application reads
nothing else (`EngineProtocol`). This line, the command line and the files of the store are the
contract between the two halves and are kept compatible between versions, because an update
replaces the application while the store and the boot hook stay.

The split puts every decision that can damage the system in the engine, where it is tested
without a device, and leaves the network-free, root-free work (choosing fonts, editing rules) to
the application.

## The crates

Every crate is a library of its own, usable outside this application, and states its contract
in its `lib.rs`:

| Crate | What it is |
| --- | --- |
| `sfnt` | Reading and rewriting SFNT fonts (OpenType, TrueType, CFF, collections) by the OpenType specification, streaming large files |
| `fontxml` | Reading and lossless editing of Android's `fonts.xml`, `font_fallback.xml` and `fonts_customization.xml` |
| `mount` | Mount namespaces, bind and tmpfs mounts, `mountinfo`, SELinux labels |
| `android` | Android system interfaces (shared with Replay Integrity) |
| `typeface-droplet` | The engine: configuration, store, generator, mounts, guard, boot hook, command line |

The engine crate is split by concern:

| Module | Role |
| --- | --- |
| `engine.rs` | `Engine`: the commands, in order (`begin`, `apply`, `boot`, `revert`, `soft_restart`, `cleanup`, the hook, `status`) |
| `plan.rs` | `FontPlan`: which installed fonts each role needs, and the generation of the documents |
| `generator.rs`, `document.rs` | `Generator` rewrites a system document; `SystemDocument` reads the originals |
| `store.rs`, `skeleton.rs` | `FontStore` installs fonts; `FontDirectory` adds them to the read-only font directories |
| `init_namespace.rs`, `root.rs` | Entering init's mount namespace and detaching generated documents; the root and capabilities required |
| `guard.rs`, `daemon.rs` | The guard and the detached processes that run it |
| `hook.rs`, `packages.rs` | The boot hook; where installed applications live before the framework starts |
| `components.rs`, `restart.rs` | Components disabled while fonts are applied; processes restarted after a change |
| `config.rs`, `preset.rs`, `pattern.rs` | The configuration, the recommended configuration and the patterns of rules |
| `state.rs`, `durable.rs`, `log.rs` | The state of the store, durable writes, the log |
| `report.rs` | What the commands print |

## The store on the device

Everything the engine keeps is in `/data/adb/typeface-droplet` (`FontStore::DEFAULT_ROOT`):

| Path | Content |
| --- | --- |
| `fonts/` | Installed fonts, `TypeFaceDroplet-<digest>.<ext>`, the digest covering the font's id, face index and family name (`FontStore::file_name`); the family name is written into the copy when the configuration asks |
| `documents/` | The generated documents, bind-mounted over the system's |
| `config.json` | The configuration applied last, which the boot hook applies |
| `state.json` | What is mounted, the guard, the components disabled, the boot it was applied in |
| `droplet.log`, `droplet.log.old` | The engine log, rotated at its size limit |
| `lock` | Held (`flock`) by every command that changes the store |
| `bin/typeface-droplet` | The copy of the engine that the boot hook runs |

The boot hook is `typeface-droplet.sh` in `/data/adb/post-fs-data.d` (Magisk) or
`/data/adb/post-mount.d` (KernelSU, APatch).

## Names of the engine

The core crate of the engine had a short name (`droplet`), which was also the name of the
executable, of the library the application packages (`libdroplet.so`) and of the copy the boot
hook runs. Every one now bears the full name of the application: `typeface-droplet` (the library
`typeface_droplet`), `libtypeface-droplet.so` (a hyphen is allowed in the name of a native library:
`isFilenameSafe` of `frameworks/base/libs/androidfw/ApkParsing.cpp` accepts it) and the copy in the
store. The names of the data in the store (its log, state and configuration) were kept, so an
update loses nothing.

The copy under its earlier name keeps running until the updated application installs the hook
again, because the scripts of the earlier version name it. Installing the hook writes the scripts
that name the new copy first, and only then removes the earlier copy (`LEGACY_EXECUTABLES`), so no
script ever names a missing file.
