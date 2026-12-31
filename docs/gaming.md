# Gaming

Blaze is the Brasa desktop with gaming switched on (`brasa.gaming.enable`).

## Gaming extras (Blaze)

- **ntsync:** the kernel's Windows-style synchronisation, which Wine and Proton 10 and later use for faster, smoother Windows games (loaded at boot, open to every user).
- **Xbox wireless adapter:** xone (and Xbox controllers over USB). It needs Microsoft's adapter firmware, the only unfree package besides Steam.
- **Graphics card control:** GPU Control (LACT: fan curves, power limit, clocks, undervolting), with AMD's overdrive switched on so the limits can move.
- **Other launchers** (Heroic for Epic and GOG, Lutris) install from the Store.

## Playing games on the desktop

- **Which screen:** games open on the main display (Settings > Displays, *Use as main display*), and follow it if you change it (restart a game that is already running).
- **Display modes:** a game's own windowed, borderless ("windowed full screen") and full-screen options all work. In borderless and full screen the game covers the menu bar and dock, so they can't come up by accident mid-game. Alt+Tab, Super or Super+D take you back to the desktop.
- **Mouse:** a game that locks or holds the mouse keeps it inside its window, and gets it back when you return to the game.
- **Dock:** to keep the dock out of the way all the time, turn on Settings > Appearance > Dock > *Hide the dock automatically*.

## High refresh, VRR and HDR

The OS provides a recent kernel and Mesa, which support all three on AMD Radeon graphics. Brasa's compositor sets the refresh rate per screen (Settings > Displays) and turns VRR on while a full-screen window (a game) is on top; it has no HDR yet (see docs/replacing-plasma.md), so a game that needs HDR can run in Gamescope. Game mode's Gamescope flags (`--hdr-enabled --adaptive-sync`) are `brasa.gaming.gameMode.gamescopeArgs` in `modules/desktop/gaming.nix`. HDR in Proton games is per game (`PROTON_ENABLE_HDR=1`), and a mode needs a DisplayPort/HDMI link with enough bandwidth. None of this has been tested on the real monitor.

## Game mode (for Spark, off)

Blaze is a desktop made for gaming and for every day: games run as ordinary full-screen windows in Brasa's compositor, with no separate console mode. Game mode is kept for Spark, off everywhere (`brasa.gaming.gameMode.enable` in `modules/desktop/gaming.nix`). Turned on, the login screen gets **Desktop** and **Game mode** buttons under the password card (starting at each person's last choice, remembered in `/var/lib/brasa-sessions`). Game mode is Gamescope owning the screen and running a launcher full screen: Steam's console-style interface (`steam -gamepadui -steamos3`, `brasa.gaming.gameMode.launcher`) until Brasa's own launcher exists. A **Game mode** app on the desktop logs out to it; Steam's **Switch to Desktop** comes back. Each switch asks for the password again for now; for Spark it will switch without one, as SteamOS does.

Tested in the VM up to Gamescope starting (with a test app in place of Steam): the VM's virtual GPU can't show Gamescope's picture, so the screen stays black there. Steam itself, Switch to Desktop and HDR/VRR still need real hardware.
