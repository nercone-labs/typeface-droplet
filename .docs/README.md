# TypeFace Droplet — developer notes

These notes record how TypeFace Droplet works, why each part is shaped the way it is, and the
options that were considered and set aside. They are written for anyone who changes the code,
human or not. The user's guide is [`docs/usage.md`](../docs/usage.md) and the command line is in
[`docs/cli.md`](../docs/cli.md); every crate's `lib.rs`
states the contract of that crate.

| Note | What it covers |
| --- | --- |
| [architecture.md](architecture.md) | The engine and its interface, the crates, the store on the device, the names of the engine |
| [engine.md](engine.md) | How fonts are applied, the guard, the boot hook and its service, uninstalling, the workspace, the parsing crates, known limitations |
| [application.md](application.md) | Why the engine keeps everything, the screens, editing, the files of an earlier version, uninstalling, background work and how failures are handled |
| [shared-code.md](shared-code.md) | The code shared with Replay Integrity and how the copies are kept equal |
| [build.md](build.md) | The build, the bundled fonts, dependencies, continuous integration and releases |

A rule that holds throughout: a behaviour these notes describe as a fix was made after a failure
on a device or in a review. Change it only with a reason that covers the failure it fixed.
