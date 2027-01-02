<p align="center">
  <img src="assets/branding/brasa-mark.svg" width="96" alt="Brasa">
</p>

<h1 align="center">Brasa</h1>

<p align="center">
  A Linux desktop built for gaming and every day, on NixOS.<br>
  Its own compositor, shell and apps, written in Rust.
</p>

<p align="center">
  <img src="docs/images/desktop.png" width="860" alt="The Brasa desktop: menu bar, glass dock and windows over the Hearth wallpaper">
</p>

> [!WARNING]
> Brasa is in early development. It runs day to day on a real desktop PC (Blaze) as well as in a virtual machine, and installed PCs update from GitHub releases, but expect rough edges. The installer has installed it on a real PC as well as in the virtual machine.

## Editions

One OS, one installer: pick an edition when you install, or switch later.

| Edition | For | What it adds |
|---|---|---|
| **Blaze** | Gaming and everyday use | Steam, Proton and GE-Proton, Protontricks, Gamescope, GameMode, MangoHud, VRR, ntsync, Xbox adapter, GPU control (LACT) |
| **Forge** | Development | Zed editor; Rust, Python, JavaScript/TypeScript, C/C++ and Go with their language servers; Podman (with `docker`); Git, GitHub CLI and delta |
| **Spark** | Handheld gaming PCs such as the ROG Ally and ROG Ally X *(later)* | A controller-first game mode |

All editions share the same desktop. Blaze and Forge can both be on one PC.

## What's inside

- **Its own desktop.** A Wayland compositor built on [Smithay](https://github.com/Smithay/smithay), with a menu bar (with a tray for background apps), a glass dock, an app menu, notifications, and login and lock screens. Windows animate on spring physics, and panels have real-time blurred glass.
- **Kindling.** Brasa's UI library on [iced](https://iced.rs), shared by every Brasa app: dark and light themes, accent colours, and sizes for desktop and handheld screens. Every colour pairing is checked for contrast in the build.
- **Brasa Settings.** Network, Bluetooth, sound, notifications, displays, appearance, screen lock, power, users, keyboard and mouse, printers, date and time, default apps and updates.
- **Everyday pieces.** Screenshots (Print), clipboard history (Super+V), night light, printing, firmware updates, Flatpak apps from Flathub, and every language's fonts plus emoji.
- **Updates you can undo.** Each update is built alongside the running system. Hold Space at boot to go back to an earlier version.
- **Private by default.** An idle Brasa machine contacts nothing, and Firefox ships without telemetry. See [what Brasa connects to](docs/privacy.md).
- **Your look everywhere.** GTK, libadwaita, Qt, KDE and COSMIC apps follow Brasa's theme and accent colour.

<p align="center">
  <img src="docs/images/settings.png" width="420" alt="Brasa Settings, Appearance page">
  <img src="docs/images/app-menu.png" width="420" alt="The app menu">
</p>

## Install

Each release is built and tested on GitHub (every change to Brasa, and NixOS's security fixes weekly), and the installer is on the [Releases page](https://github.com/aj23-code/brasa-os/releases):

**[Download brasa-installer.iso](https://github.com/aj23-code/brasa-os/releases/latest/download/brasa-installer.iso)**

Write it to a USB stick, boot from it and follow the installer. New to NixOS? Read [Using Brasa](docs/using.md) first. It downloads the system as it installs, so you'll need an internet connection. Brasa's own programs come prebuilt from its binary cache, so it doesn't compile them on the PC. Blaze takes about 10 GB.

**Hardware:** AMD Ryzen and Intel Core processors; AMD Radeon graphics (tried day to day) and NVIDIA GeForce GTX 16 / RTX 20 series and newer (built, not yet tried on a real PC). The installer picks the drivers for what it finds. Not yet: older NVIDIA cards, and laptops with both Intel and NVIDIA graphics.

## Documentation

| | |
|---|---|
| [Using Brasa](docs/using.md) | Getting around the desktop (shortcuts, windows, the dock, several screens), installing apps and programs, where the configuration lives (`/etc/brasa`, not `/etc/nixos`), updates and going back; written for people new to NixOS |
| [The desktop](docs/desktop.md) | Compositor, shortcuts, login and lock, screenshots, clipboard, app theming |
| [Kindling](docs/kindling.md) | The UI library and the shell's panels: bar and tray, dock, menus, notifications |
| [Settings](docs/settings.md) | Every Settings page and how it works |
| [Gaming](docs/gaming.md) | Playing games on the desktop (screens, display modes, the mouse), Blaze's gaming pieces, VRR and HDR, and game mode for Spark |
| [Installing and booting](docs/installing.md) | Manual install, the boot menu, SSH |
| [Privacy](docs/privacy.md) | Everything a Brasa machine contacts, and why |
| [Direction](docs/direction.md) | Where Brasa is heading and why |
| [Working on Brasa](docs/development.md) | Repo layout, building, the test VM |
| [Changelog](CHANGELOG.md) | What changed, and when |

## Build it yourself

You only need [Podman](https://podman.io): Nix and Cargo run inside containers, so nothing else gets installed on your machine.

```bash
./nix.sh flake check path:. --no-build   # check the configuration
./cargo.sh test                          # run the Rust tests
BRASA_VM_HOST=blaze ./vm.sh start        # boot Blaze in a VM (VNC on localhost:5900)
```

More in [Working on Brasa](docs/development.md).

## License

Brasa's source code is [MIT licensed](LICENSE). The Brasa name, edition names, logo and boot artwork aren't covered by it and remain all rights reserved (see [BRANDING.md](assets/BRANDING.md)). Apps and projects Brasa includes or builds on keep their own licenses; they're credited in [CREDITS.md](CREDITS.md).
