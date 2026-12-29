# Using Brasa

Brasa is built on NixOS, so a few things work differently from other Linux systems.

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
