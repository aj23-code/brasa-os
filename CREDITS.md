# Credits

Brasa is built on other people's work. Thank you to everyone below.

Brasa's own code (the compositor, shell, Kindling, Settings, the login and
lock screens, the installer, Calculator and Image Viewer) is under Brasa's
[license](LICENSE). The projects here keep their own licences; Brasa ships
them unchanged, except where noted.

## Apps Brasa includes

Brasa shows some of these under plain names, with icons drawn for Brasa
(`assets/icons/apps`) so they follow the accent colour; Steam, which is
proprietary, keeps its own name and icon. The apps themselves
are not changed, and their names, logos and trademarks belong to their owners.

| Shown as | App | By | Licence |
|---|---|---|---|
| Files | [COSMIC Files](https://github.com/pop-os/cosmic-files) | System76 | GPL-3.0 |
| Terminal | [COSMIC Terminal](https://github.com/pop-os/cosmic-term) | System76 | GPL-3.0 |
| Text Editor | [COSMIC Text Editor](https://github.com/pop-os/cosmic-edit) | System76 | GPL-3.0 |
| Media Player | [COSMIC Media Player](https://github.com/pop-os/cosmic-player) | System76 | GPL-3.0 |
| Store | [COSMIC Store](https://github.com/pop-os/cosmic-store) | System76 | GPL-3.0 |
| System Monitor | [Mission Center](https://gitlab.com/mission-center-devs/mission-center) | Mission Center developers | GPL-3.0 |
| Firefox | [Firefox](https://www.mozilla.org/firefox/) | Mozilla | MPL-2.0. Firefox is a trademark of the Mozilla Foundation |
| Steam (Blaze) | [Steam](https://store.steampowered.com/) | Valve | Proprietary, redistributable. Steam is a trademark of Valve |
| GPU Control (Blaze) | [LACT](https://github.com/ilya-zlobintsev/LACT) | Ilya Zlobintsev | MIT |

Apps installed from the Store come from [Flathub](https://flathub.org) and
keep their own names and icons.

## What Brasa is built on

| Project | Used for | Licence |
|---|---|---|
| [NixOS and Nixpkgs](https://nixos.org) | The operating system underneath, and every package | MIT |
| [Linux](https://kernel.org) | The kernel | GPL-2.0 |
| [Smithay](https://github.com/Smithay/smithay) | The compositor's foundation | MIT |
| [iced](https://github.com/iced-rs/iced) | Brasa's user interface toolkit | MIT |
| [iced_layershell](https://github.com/waycrate/exwlshelleventloop) | The bar, dock and other shell panels | MIT |
| [libcosmic](https://github.com/pop-os/libcosmic) (cosmic-theme, cosmic-config) | Giving COSMIC apps Brasa's colours | MPL-2.0 |
| [cosmic-text](https://github.com/pop-os/cosmic-text) | Text in the compositor | MIT or Apache-2.0 |
| [zbus](https://github.com/dbus2/zbus) | Talking to system services | MIT |
| [oo7](https://github.com/linux-credentials/oo7) | The keyring for saved passwords | MIT |
| [greetd](https://sr.ht/~kennylevinsen/greetd/) | Starting the login screen | GPL-3.0 |
| [PipeWire](https://pipewire.org) | Sound and screen sharing | MIT |
| [xdg-desktop-portal-wlr](https://github.com/emersion/xdg-desktop-portal-wlr) | Screen sharing for apps | MIT |
| [grim](https://gitlab.freedesktop.org/emersion/grim) and [slurp](https://github.com/emersion/slurp) | Screenshots | MIT |
| [cliphist](https://github.com/sentriz/cliphist) and [wl-clipboard](https://github.com/bugaevc/wl-clipboard) | Clipboard history | GPL-3.0 |
| [xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite) | Older (X11) apps, Steam included | MPL-2.0 |
| [adw-gtk3](https://github.com/lassekongo83/adw-gtk3) | The base look for GTK 3 apps | LGPL-2.1 |
| [qt6ct](https://www.opencode.net/trialuser/qt6ct) and qt5ct | Brasa's colours in Qt apps | BSD-2-Clause |
| [CUPS](https://openprinting.github.io/cups/) | Printing | Apache-2.0 |
| [fwupd](https://fwupd.org) | Firmware updates | LGPL-2.1 |
| [Flatpak](https://flatpak.org) | Apps from the Store | LGPL-2.1 |
| [Plymouth](https://www.freedesktop.org/wiki/Software/Plymouth/) | The boot animation | GPL-2.0 |
| [Gamescope](https://github.com/ValveSoftware/gamescope) | Games in their own compositor (Blaze) | BSD-2-Clause |
| [MangoHud](https://github.com/flightlessmango/MangoHud) | The in-game performance overlay (Blaze) | MIT |
| [GameMode](https://github.com/FeralInteractive/gamemode) | Performance while gaming (Blaze) | BSD-3-Clause |
| [xone](https://github.com/dlundqvist/xone) | Xbox wireless adapters (Blaze) | GPL-2.0 |

## Icons and fonts

| Project | Used for | Licence |
|---|---|---|
| [Phosphor Icons](https://phosphoricons.com) | Kindling's interface icons (`ui/kindling/icons/phosphor`) | MIT |
| [Inter](https://rsms.me/inter/) | Brasa's interface font | OFL-1.1 |
| [Space Grotesk](https://github.com/floriankarsten/space-grotesk) | Display text (titles, the clock, Calculator's answers) | OFL-1.1 |
| [Noto](https://fonts.google.com/noto) and Noto Color Emoji | Every other script, and emoji | OFL-1.1 (emoji: OFL-1.1 and Apache-2.0) |

Rust crates Brasa's code builds on are listed with their versions in
`ui/Cargo.lock`, each under its own licence.
