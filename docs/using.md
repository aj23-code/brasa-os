# Using Brasa

Brasa is built on NixOS, so a few things work differently from other Linux systems. The desktop itself works much like Windows; [Getting around the desktop](#getting-around-the-desktop) covers it first.

## Getting around the desktop

### Keyboard shortcuts

Super is the Windows key.

| Shortcut | What it does |
|---|---|
| Super (tap) | Open or close the app menu, like Start |
| Alt+Tab | Switch windows. Hold Alt for a panel of window cards with live pictures; Tab, Shift+Tab or the arrow keys move the pick, letting go of Alt goes to it, Escape cancels. A quick Alt+Tab goes back to the last window. With only one window open, it goes to the desktop and back |
| Super+D | Show the desktop; again brings the windows back |
| Super+E | File manager |
| Super+I | Settings |
| Super+Enter | Terminal |
| Super+L | Lock |
| Super+V | Clipboard history |
| Print or Super+Shift+S | Screenshot of an area (Shift+Print: every screen) |
| Super+Q or Alt+F4 | Close the window |
| Super+M | Minimise |
| Super+Up / Super+Down | Maximise / restore (Down also un-snaps) |
| Super+Left / Super+Right | Snap to that half of the screen; again moves on to the next screen |
| Super+Shift+Left / Right | Move the window to the next screen |
| Super+F | Full screen |
| Super+Tab | Next window |
| Super+drag / Super+right-drag | Move / resize a window from anywhere in it |

### Windows

- **Title bars:** drag to move, double-click to maximise, and buttons to minimise, maximise and close. Drag a window's edges to resize it.
- **Snapping:** drag a window by its title bar against the left or right edge of a screen to fill that half, or against the top to maximise it. A highlight shows where it will go. Drag it away to get its earlier size back. Where two screens meet, let go right at the edge to snap, or keep going to move the window across.
- **New windows** open on the main display.

### The dock

- **Clicking an app's icon** starts it, brings its window up, or sends it down to the dock if it is already in front. With several windows, clicking shows them all.
- **Previews:** resting the pointer on an icon shows live pictures of its windows. Click one to bring it up, or its × to close just that window.
- **Under each icon:** a dot means one window is open, a short line means several.
- **Right-click an icon** for New window, the app's own actions (such as a private window in a browser), Keep in dock or Remove from dock, and Close window (Close all windows when there are several).
- **Hiding:** the dock slides away while a maximised or full-screen window is in front on the main display, leaving a small tab; push the pointer against the bottom edge to bring it back. To keep it hidden all the time, turn on Settings > Appearance > Dock > *Hide the dock automatically*.

### More than one screen

The menu bar and dock stay on the **main display**, and new windows and games open there. Choose it in Settings > Displays with *Use as main display*; without a choice it's the leftmost screen. Changing it moves the bar and dock straight away.

## How NixOS is different

On most Linux systems you change the system one command at a time (`apt install`, editing files in `/etc`), and it slowly drifts into a state nobody wrote down. NixOS works the other way: the whole system is described in a few configuration files, and **rebuilding** turns that description into the running system.

What that means day to day:

- **To add or change something system-wide, edit the configuration and rebuild.** There's no `apt install` for the system. Files in `/etc` that NixOS manages are read-only links; editing them directly doesn't stick.
- **Every rebuild is a new version of the system.** The old one is kept, so a change that breaks something is undone by starting the previous version (see [Updates and going back](#updates-and-going-back)).
- **Programs live in `/nix/store`,** each in its own folder, not in `/usr/bin`. Programs downloaded from a website are built for other Linux systems and expect libraries in the usual places; Brasa turns on `nix-ld`, which provides the common ones, so most of them run. One that still fails to start probably needs a library outside that set: prefer the Store or a package from NixOS, or add the library to `programs.nix-ld.libraries` in your configuration.
- **Your own files are yours as usual.** Your home folder, documents, games and app settings work like on any other system.

## Installing apps

Use the **Store**. It installs apps from Flathub, which run in a sandbox and update on their own, without a rebuild. Most apps you'd want are there.

Use the configuration (below) instead for command-line tools, drivers and services, and anything that isn't in the Store. As a rule: apps with a window come from the Store, everything else from the configuration.

## Where your PC's configuration lives

Brasa keeps it in **`/etc/brasa`**, not `/etc/nixos`. There is no `/etc/nixos/configuration.nix`.

| File | What it is |
|---|---|
| `/etc/brasa/configuration.nix` | This PC's own settings: name, user, editions, language, keyboard. Yours to edit. |
| `/etc/brasa/hardware.nix` | The hardware the installer found (disks, drivers). Usually left alone. |
| `/etc/brasa/flake.nix` | Which Brasa release the PC runs. Settings > Updates changes it; leave it to that. |

Updates only change the release line in `flake.nix`, so your edits to `configuration.nix` are kept.

## Adding a program to the system

For command-line tools or anything not in the Store, add it to `configuration.nix`:

1. Open it as administrator:
   ```bash
   sudoedit /etc/brasa/configuration.nix
   ```
2. Change the first line from `{ ... }:` to `{ pkgs, ... }:`, and add a line inside the braces, for example:
   ```nix
   environment.systemPackages = [ pkgs.htop pkgs.ffmpeg ];
   ```
   Package names are listed at [search.nixos.org](https://search.nixos.org/packages).
3. Apply it:
   ```bash
   sudo nixos-rebuild switch --flake /etc/brasa#local
   ```
   The `#local` part is needed: it's the name of the PC's configuration in `flake.nix`.

**Unfree software:** Brasa allows only the unfree packages it needs (Steam, and the Xbox wireless adapter's firmware). To allow all, add `nixpkgs.config.allowUnfree = true;` to `configuration.nix`.

## Trying a program without installing it

```bash
nix shell nixpkgs#htop
```

opens a shell with the program in it. Nothing is added to the system, and the weekly clean-up removes it later. For an unfree program, put `NIXPKGS_ALLOW_UNFREE=1` in front and add `--impure`.

## Updates and going back

Settings > Updates moves the PC to the newest Brasa release; it takes effect at the next restart. If a change (an update, or your own edit) breaks something, restart and **hold Space** while the PC powers on: the boot menu lists the last 5 versions of the system, and picking an older one starts it as it was. See [Installing and booting](installing.md#boot-menu).
