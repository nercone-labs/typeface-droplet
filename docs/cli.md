# The command line

Everything the app does is done by its engine, and every operation of the app can be run from a
root shell as well. The engine is the native library of the app, and a copy of it lives in the
store once the fonts were applied with the boot hook on:

```sh
su
E=/data/adb/typeface-droplet/bin/typeface-droplet
# Or the app's own copy (the path changes with every update of the app):
E=$(dirname "$(pm path dev.nercone.typefacedroplet | head -n 1 | cut -d: -f2)")/lib/arm64/libtypeface-droplet.so
$E --help
```

Every command and subcommand has `--help`.

## Output

Every command prints one line of JSON and exits with 0 when it succeeded, 1 when it failed:

```json
{"ok": true, "result": {...}, "log": [{"time": ..., "level": "info", "message": "..."}]}
{"ok": false, "error": {"kind": "refused", "message": "..."}, "log": [...]}
```

A command line that cannot be parsed prints the usage to standard error, the error (of kind
`usage`) as JSON to standard output, and exits with 2. `--help` and `version` exit with 0.

## Options of every command

| Option | Default | Meaning |
| --- | --- | --- |
| `--store DIR` | `/data/adb/typeface-droplet` | Where the engine keeps everything (an absolute path) |
| `--package NAME` | `dev.nercone.typefacedroplet` | The app the engine belongs to: its APK holds the bundled fonts |

They may stand before or after the command.

## Commands

### The system

| Command | What it does |
| --- | --- |
| `state` | Everything the app shows: the engine, the system, the configuration being edited, the library, the chosen fonts and the settings |
| `status` | What is applied, mounted and served |
| `apply` | Applies the configuration being edited, and installs or removes the boot hook as the settings say |
| `revert` | Restores the original fonts |
| `soft-restart [--seconds N]` | Restarts every app and the system services, for systems whose font service does not reload |
| `families` | The font families of the system, each with the rule that matches it |
| `after-boot` | Applies what was applied last if it is not shown, as the app does after a boot |
| `uninstall` | Restores the device as it was before TypeFace Droplet and removes the store, the boot hook and its service (see "Uninstalling" in [usage.md](usage.md)) |

### The fonts

| Command | What it does |
| --- | --- |
| `library list` | The fonts you can choose: the bundled ones and the ones you imported |
| `library import FILE [--name NAME]` | Imports a TTF, OTF or TTC file; `NAME` is the name shown for it (the file name by default) |
| `library remove ID` | Removes an imported font that no role uses |
| `library rename ID [NAME]` | Sets the family name written into a font; without a name, the default one |
| `library export ID --to DIR` | Copies a font into a directory, as `<id>.<format>`, owned and labeled as the directory is |
| `select SLOT [ID]` | Chooses a font for `sans`, `sans-italic`, `serif`, `serif-italic`, `mono` or `mono-italic`; without an id the slot is emptied |

A font is named by its id, the SHA-256 of its file, as `library list` shows it.

### The configuration

Changes are made to the configuration being edited; `apply` applies them. Roles and rules are
given as JSON, in the form `config show` prints them.

| Command | What it does |
| --- | --- |
| `config show` | Prints the configuration being edited |
| `config import FILE` | Replaces it with the configuration of a file |
| `config reset` | Returns to the recommended configuration with the bundled fonts |
| `config role set NAME ROLE` | Replaces the role `NAME` (renaming it in every rule), or adds `ROLE` when there is no role `NAME` |
| `config role remove NAME` | Removes a role and every use of it |
| `config rule add RULE [--at N]` | Adds a rule, at the end or at position `N` (from 0) |
| `config rule replace OLD NEW` | Replaces a rule in its place |
| `config rule remove RULE` | Removes a rule |
| `config rule move RULE --by N` | Moves a rule `N` places, negative for earlier |
| `config assign FAMILY --role ROLE` or `--font ID` | Gives one family of the system a role or a single font, by a rule that goes first |
| `config component add\|remove COMPONENT` | Components (`package/class`) disabled while the fonts are applied |
| `config restart add\|remove TARGET` | What is restarted after applying: a package, `@home` or `@background` |
| `config guard SECONDS` | How long the guard watches the system after a change; 0 turns it off |
| `config unknown-versions on\|off` | Whether font configuration files of newer Android versions are accepted |

### The settings

| Command | What it does |
| --- | --- |
| `settings show` | Prints the settings |
| `settings set boot-hook on\|off` | Whether the root manager applies the fonts while the system starts |
| `settings set apply-after-boot on\|off` | Whether the fonts are applied after a boot when they are not shown |

### Other

| Command | What it does |
| --- | --- |
| `hook install` / `hook remove` | The boot hook; `apply` and `settings set boot-hook` keep it as the settings say |
| `migrate DIR` | Takes over the data of the app of version 3.0 or earlier from its files directory; the app runs it by itself after an update |
| `inspect FILE`, `hash FILE` | Describes a font file; its SHA-256 |
| `preset FILE`, `validate FILE` | The recommended configuration for a preset file; the problems of a configuration file |
| `version` | The version of the engine and of the configuration format |

The commands that the boot scripts and the app run by themselves (`boot`, `service`, `guard`,
`cleanup`) are not listed in `--help`.

## Example

```sh
$E library import /sdcard/Download/MyFont.ttf --name "My Font"
$E select sans 3f1c…   # the id that library import printed
$E apply
```
