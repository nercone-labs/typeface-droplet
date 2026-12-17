# Using TypeFace Droplet

TypeFace Droplet replaces the fonts of the system while it runs, without a reboot and without a
module. It writes new font configuration files and lays them over the system's; your system
partition is never changed, and **Restore** returns to the original fonts at once.

## Requirements

- Android 13 (API 33) or later.
- Root with **Magisk**, **KernelSU** or **APatch**, and a way for the app to use it: the root
  manager's `su`, **Sui**, or **Shizuku started with root**. A Shizuku started through wireless
  debugging or ADB runs as the shell user, which cannot change the fonts of the system; the app says
  so.
- The root must be **unrestricted**. Magisk's "Restrict" policy and similar profiles of other root
  managers run the app as root without the capabilities of root; the app detects this and explains
  how to grant full access.

## First run

1. Open the app. It asks for the permission it needs: the Shizuku dialog, or the root manager's
   `su` prompt. On KernelSU and APatch, allow the app in the manager first, then tap **Check
   again**. If nothing can run as root, the Home screen lists each way and what it lacks.
2. Choose fonts on **Fonts** (the bundled Nercone fonts are chosen at first).
3. Tap **Apply** on the Home screen. The fonts change at once for apps started from then on; the
   system interface, the home screen and the background apps are restarted so that they pick them
   up. When the font service of the system cannot reload by itself, the app says that a soft restart
   is needed and offers **Restart softly**, which restarts the system services and every app without
   rebooting.

## Finding your way

The app has four places: **Home**, **Fonts**, **Customize** and **Settings**, in a bar at the
bottom of the screen, or in a rail at its side when the window is wide (a tablet, a foldable
opened, landscape).

Every screen starts with the same notices when they apply: the outcome of the last operation
(with **Show log** and **Dismiss**), and **Changes not applied yet** with **Apply now** when the
fonts, their names, the rules or the options changed since the fonts were applied. Importing a
font into the library does not count as a change: only the fonts the rules use are installed.

### Home

- The **verdict**: your fonts are active, the original fonts are active, the guard restored the
  original fonts, root is needed or restricted, or the system could not be read (with **Check
  again**). **Apply** and **Restore** are in it.
- **Details**: the privilege in use, what happens at boot, the guard, the disabled components and
  the engine log. Tapping one opens the page of the settings it is about.
- **Preview**: each kind of text in the chosen fonts. Tapping it opens Fonts. In a wide window the
  preview stands beside the verdict.

### Fonts

Choose a font for sans-serif, serif and monospace text, each upright and italic, from the library:
the bundled Nercone fonts (Nercone Sans, Serif and Mono CJK NF 6.0.0, variable) and the fonts you
**Import** (TTF, OTF or TTC). A font can be imported at any time, also while the app is checking or
changing the system. Tap a font of the library to see it, to set the family name written into it,
or to remove an imported font that no role uses.

### Customize

Roles (sets of fonts) and the rules that decide which families of the system each role replaces,
for those who want more than the three kinds of text. The **System** tab lists the families of the
system and lets you assign a role or a single font to one of them. Editing a role or a rule switches
from the recommended rules to rules edited by hand; **Reset** returns to the recommended ones. What
you are typing in a dialog is kept when the screen rotates.

A rule's pattern matches family names, case-sensitively: `*` stands for any text (also none) and `?` for one character. Patterns are matched exactly as the
engine matches them, so the System tab shows what applying will do.

### Settings

Settings is a list of pages, each with a summary of what it is set to; **Back** leaves a page, then
returns to Home.

- **Privilege**: automatic (Sui or Shizuku when it runs as root, `su` otherwise), Shizuku or Sui
  only, or `su` only.
- **At boot**: whether the root manager applies the fonts while the system starts (the boot hook,
  before any app), and whether this app applies them after the boot when they are not active.
- **Applying**: what is restarted after applying and restoring (the system interface, the home
  screen, the background apps, and packages you add), and how long the **guard** watches the system
  after a change (below).
- **Components**: the downloadable fonts of Google Play services, and other components, disabled
  while the fonts are applied and enabled again when they are restored.
- **Advanced**: reset to the recommended configuration, and whether to accept font configuration
  files of Android versions newer than this one knows.
- **About**: the version, where the engine keeps its files, the license of the bundled fonts, and
  what to do before uninstalling.

## The guard

A font that the system cannot handle could make it crash again and again. After every change, and
at every boot, a guard watches the system for the time set in **Applying** (60 seconds by default).
If the system crashes in that time, the guard removes your fonts at once, the original fonts come
back, and they are not applied at boot again until you apply them by hand. The Home screen then
says that the guard restored the original fonts.

## Updates of the app

Updating the app keeps your library, your configuration and the applied fonts. When an update brings
a new release of the bundled fonts, your choices move to the new release, and **Changes not applied
yet** offers it; until you apply it, the fonts applied before stay, also after a reboot.

Nothing of the app is backed up or moved to a new device. On a new device, choose and apply the fonts
again.

## Where the files are

The engine keeps everything in `/data/adb/typeface-droplet/`: the installed fonts, the generated
font configuration files, the configuration applied last (which the boot hook applies), its state,
its log (`droplet.log`) and the copy of the engine that the boot hook runs. The boot hook is
`typeface-droplet.sh` in `/data/adb/post-fs-data.d` (Magisk) or `/data/adb/post-mount.d` (KernelSU,
APatch).

## Uninstalling

Tap **Restore** before uninstalling, so that the original fonts are back and the disabled
components are enabled again. If you uninstall without it, the boot hook notices at the next boot,
applies nothing, and once the system has started and the package manager confirms that the app is
gone, restores the components and removes the hook and `/data/adb/typeface-droplet/`.
