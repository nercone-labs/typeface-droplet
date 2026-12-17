<img width="1920" src="https://raw.githubusercontent.com/nercone-dev/website/refs/heads/main/public/static/assets/images/projects/labs/typeface-droplet/header.png" />

# TypeFace Droplet

An app that changes the system fonts of a rooted Android device, at once and without a reboot.
The successor of the [TypeFace Magic](https://github.com/nercone-labs/typeface-magic/) Magisk
module.

- **No reboot, no module.** The fonts are laid over the system's while it runs; the system
  partition is never changed, and **Restore** brings the original fonts back at once.
- **Simple or detailed.** Choose a font for sans-serif, serif and monospace text, or write roles and
  rules that decide which font families of the system each font replaces.
- **Safe.** A guard watches the system after every change and at every boot, and restores the
  original fonts if the system crashes.
- **Bundled fonts.** Nercone Sans, Serif and Mono CJK NF 6.0.0 (variable, with italics); import
  your own TTF, OTF or TTC.

Works with Magisk, KernelSU and APatch, through `su`, Sui or Shizuku started with root, on Android
13 and later.

## Documentation

- [Using TypeFace Droplet](docs/usage.md): requirements, first run, every screen, the guard,
  updates, where the files are and uninstalling.
- [Developer notes](.docs/README.md): how it works and why it is built the way it is.

## How it is built

The app is a small Kotlin interface (Jetpack Compose, Material 3 Expressive) and a Rust engine that
does everything that needs root:

- `crates/sfnt` — reading and rewriting OpenType fonts.
- `crates/fontxml` — Android's font configuration files (`fonts.xml`, `font_fallback.xml`,
  `fonts_customization.xml`), edited losslessly.
- `crates/mount` — mount namespaces, bind and tmpfs mounts, `mountinfo`, SELinux labels.
- `crates/android` — Android system interfaces (shared with
  [Replay Integrity](https://github.com/nercone-labs/replay-integrity)).
- `crates/typeface-droplet` — the engine.

```sh
cargo test --workspace
./gradlew :app:assembleDebug -Pengine.abis=arm64-v8a
```

Building needs Rust (with the Android targets), the Android SDK and NDK; see
[.docs/build.md](.docs/build.md).

## License

See [LICENSE](LICENSE). The bundled fonts are licensed under the SIL Open Font License 1.1
([fonts/OFL.txt](fonts/OFL.txt)).
