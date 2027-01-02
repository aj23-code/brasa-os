# Replacing Plasma with Brasa's own desktop

The plan for retiring KDE Plasma, the interim desktop (`modules/desktop/session.nix`),
in favour of Brasa's compositor and Kindling shell on Blaze and Forge. Written
2026-12-09; update it as pieces land. Design background is in the design doc
("Desktop shell", "Kindling foundations", "Installer").

## What Plasma does for us today

| Area | Plasma piece | What Brasa needs | State (2026-12-09) |
|---|---|---|---|
| Compositor | KWin | Smithay compositor: window management, multi-monitor, scaling, XWayland (Steam, older apps), layer-shell (bar, dock), session lock, screen capture, VRR/HDR for Blaze | First version (2026-12-09, `ui/compositor`): desktop and kiosk modes, layer-shell, Kindling title bars, shadows, rounded corners, wallpaper, XWayland through xwayland-satellite; runs the test VM's session (`hosts/desktop-brasa`). Blur behind glass panels and the window list for the dock (minimise, running dots) added 2026-12-11. Screen capture added 2026-12-15 (wlr-screencopy; screen sharing and screenshots through xdg-desktop-portal-wlr and PipeWire; whole screens only). Missing: session lock, output configuration, multi-GPU, fractional output scale, VRR/HDR. VRR for full-screen windows added 2026-12-16; HDR and tearing still missing. Not yet run on real hardware |
| Shell | Plasma panel | Menu bar with app menus, dock, wallpaper layer, launcher/app grid, window switcher, workspaces, volume/brightness OSD, shortcuts | Bar, dock and status menus exist as a test (`ui/panel-test`, `ui/kindling/src/shell.rs`) with placeholder data. App menu (all apps in a grid with search, from the dock's first button) added 2026-12-15, with keeping, removing and rearranging the dock's apps. Motion for the dock, menus and app menu, and window open, close, minimise and maximise in the compositor, added the same day |
| Status menus | Plasma applets | Live data: NetworkManager, BlueZ, PipeWire/WirePlumber (sound), UPower (battery), MPRIS (media), a notification daemon (`org.freedesktop.Notifications`) | Live (2026-12-11, `ui/services`): network, Bluetooth, sound, battery and power modes, media, with actions. Notification server, popups and the bell menu with do not disturb added 2026-12-12. Also 2026-12-12: Wi-Fi password prompt in the menu (WPA/WPA2/WPA3), Bluetooth nearby devices and pairing (the bar is the pairing agent), microphones in the sound menu, the Brasa menu's power items through logind with About Brasa, and a calendar under the clock. Missing: WEP (not planned); enterprise and hidden Wi-Fi are in Settings' Network page; lock screen (Bluetooth PIN entry, notification sounds and per-app notification settings added 2026-12-29) |
| Login and session | SDDM, KWallet, polkit agent | Login screen (greetd + a Kindling greeter), lock screen, secrets keyring, polkit agent, XDG portals (file chooser, screen share), session start via systemd user units | Done 2026-12-13 (`ui/login`): login screen (brasa-greeter on greetd), lock screen (brasa-lock, ext-session-lock, PAM, fail-safe) started by brasa-lockd (menu, Super+L, before sleep), session start through `brasa-session.target`, portals (Brasa settings portal; files and screen sharing through GTK's). 2026-12-13: lock after 5 minutes idle (compositor, honours idle-inhibit), Sleep/Restart/Shut Down on the login screen, polkit agent (brasa-polkit-agent + brasa-admin-prompt, through polkit's socket helper), keyring (oo7, unlocked by PAM at login). 2026-12-14: screens off when idle, settings file (`ui/config`), display settings while running (wlr-output-management, EDID identities, saved arrangements), panels as restarting user services. Brasa's keyring prompt and keeping the keyring's password in step with your own (Settings > Users) added 2026-12-27 |
| Settings | System Settings | Brasa Settings: display, network, Bluetooth, sound, appearance (theme, accent, wallpaper), users, power, keyboard/mouse, default apps, updates | Started 2026-12-14 (`ui/settings`, `brasa-settings`): Displays (mode, refresh, scale, on/off, keep-or-go-back countdown, saved per screen), Appearance (dark/light, accent colour, background, all followed live by the compositor, panels, apps and the portal) Screen lock (idle times), and Network, Bluetooth and Sound (2026-12-14); the bar's settings items open them and the interim tools are gone. Power, Users, Keyboard & mouse, Default apps and About followed the same day. Waiting: Updates (needs an update mechanism for installed PCs) |
| Core apps | Dolphin, Konsole, Kate, Gwenview, Ark, Discover | Files, terminal, editor, image viewer, archives, system monitor | Decided 2026-12-14: the COSMIC apps (COSMIC Files, which also opens and makes archives, Terminal, Text Editor, Media Player, Store), themed by Brasa through COSMIC's theme settings; an image viewer of Brasa's own in Kindling; Mission Center as the system monitor; PDFs open in Firefox. Installed and made the defaults the same day, in Kindling's colours (COSMIC's theme built by `brasa-cosmic-theme`, and brasa-portal standing in for the part of COSMIC's settings daemon that tells apps about changes). The Store with Flatpak and Flathub added the same day. Brasa's Image Viewer (`ui/viewer`) followed the same day |
| Third-party look | Breeze | GTK and Qt themes generated from Kindling's tokens, cursor and app icon themes; Brasa's own apps get their own app icons | GTK and Qt done 2026-12-14: adw-gtk3 and libadwaita in Kindling's colours, qt5ct/qt6ct with Fusion in Kindling's colours, written by brasa-portal and followed live (libadwaita's accent on restart). Pointer and icon themes: Bibata Modern Classic and Papirus (orange folders, dark or light variant to suit the mode), added 2026-12-29. Brasa's own apps have their own app icons (Settings, the installer, Files, Store, the image viewer and the rest). KDE apps' colour scheme (kdeglobals) added the same day, for coverage |
| Leftovers | — | Replace the Plasma-only first-login wallpaper setter (`plasma-apply-wallpaperimage`); privacy audit of outbound connections (deferred until Plasma is gone) | Wallpaper setter removed with Plasma (2026-12-15). Privacy check done 2026-12-15 ([privacy.md](privacy.md)) |

## Order

1. **Compositor** (own session, `ui/compositor` or similar). The long pole and the
   blocker for removing Plasma. First milestone: a kiosk-mode compositor every edition
   can share, then the desktop features above. Done when the plain desktop test VM can
   log straight into it and run a terminal, a browser and the Kindling bar and dock.
   **Status 2026-12-09:** met in the VM (`BRASA_VM_HOST=desktop-brasa ./vm.sh start`):
   foot, Firefox, the Kindling gallery, bar and dock run, with the VM-only caveat that
   panels use iced's CPU renderer there (see README). Next for the compositor: run it on
   the real PC (Blaze), session lock, screen capture (portal), output settings, then
   kiosk mode for the installer instead of cage. (Blur and the dock's window list landed
   2026-12-11.)
2. **Status menus on real services**, in parallel with 1. They are layer-shell clients,
   so they run and can be tested on Plasma in the VM now. Includes the notification
   daemon. Keep icons hardware-aware (Bluetooth, Wi-Fi, wired only when the hardware
   exists).
3. **Login, lock and session start.** With 1 and 2 done, add a Plasma-free test config
   (e.g. `hosts/desktop-kindling`) and boot it in the VM. **Status 2026-12-13:** login
   and lock screens and session start done in `hosts/desktop-brasa`; idle lock, admin
   prompt (polkit agent), login-screen power buttons and the keyring (oo7) followed
   the same day. Screen work done 2026-12-14 (screens off when idle, the settings file
   `~/.config/brasa/settings.toml`, display settings over wlr-output-management, two
   screens in the VM), so Settings has real pieces to drive. Next: the Settings app
   (Displays and Lock pages over those; appearance moves into the file then).
4. **Settings app**, then GTK/Qt theming and the core app choices. Hand-off brief:
   [settings-app.md](settings-app.md). **Status 2026-12-14:** `ui/settings` with the
   Displays and Screen lock pages, opened from the bar; Appearance, then Network,
   Bluetooth and Sound, then Power, Users, Keyboard & mouse, Default apps and About
   followed. Updates built 2026-12-17 (`modules/desktop/updates.nix`): nixpkgs updates and firmware; Brasa's own code waits for a place to publish from. GTK and Qt theming done the same day, and the core apps chosen (see the table). COSMIC apps, Mission Center and the defaults installed the same day. The COSMIC Store with Flathub followed. Brasa's own app icons and Image Viewer followed. Next: remove Plasma from the Brasa machines once the VM is usable day to day (step 5).
5. **Remove Plasma** from `modules/desktop/` once the Plasma-free VM is usable day to
   day. Blaze keeps Plasma until gaming works on our compositor (see "Games" below).
   Then the privacy pass (including what checking Flathub for updates sends).
   **Done 2026-12-15, Blaze included:** Plasma was removed
   everywhere at once and fix what comes up rather than wait. `modules/desktop/session.nix`
   (Plasma, SDDM, the first-login wallpaper setter) is gone, the `brasa.session`
   switch with it, and the Brasa session is every machine's desktop, with its
   bar, dock and notifications as session defaults (they were set only in the
   test VM before) and Firefox. `hosts/desktop-brasa` folded into `hosts/desktop`.
   Open because of it: HDR and tearing on the desktop (VRR added 2026-12-16); the wallpaper setter isn't needed (Brasa reads its own wallpapers).
   Game mode (2026-12-17): built, then kept off. Blaze is a desktop made for
   gaming and for every day, with no console mode; game mode (a Gamescope
   session on the login screen) is for Spark, behind
   `brasa.gaming.gameMode.enable` (see below). NixOS's own Steam session is no
   longer used.

## Compositor choice: Smithay

Smithay (Rust, MIT): matches Kindling and the rest of the stack, is a toolkit rather
than a finished compositor (lightweight; we only take what we use), and is proven by
COSMIC and niri. Forking cosmic-comp or niri would start faster but both are GPL-3.0;
wlroots is C; KWin is what we are leaving. Known gap: HDR and the Wayland
colour-management protocol are still maturing in Smithay. Re-check its status when
compositor work starts.

## Games: on the desktop directly, Gamescope for game mode

Decided 2026-12-16 (replacing the 2026-12-09 plan, which ran desktop games inside
Gamescope too): don't build our own game compositor; Gamescope (Valve, as on the Steam
Deck) already does HDR, VRR, frame limiting, FSR upscaling and the Steam integration a
game session needs, and a Valve team keeps it up. Distros do the same (Bazzite and
CachyOS boot handhelds into a Gamescope session; their desktops run games directly).
So:

- **Blaze's desktop:** games run directly in our compositor as ordinary (usually
  full-screen) windows, as on KDE or GNOME. Done: full-screen windows are scanned out
  directly when they can be, and variable refresh rate turns on while a full-screen
  window is on top (screens that can switch it without a modeset; `BRASA_VRR=off`
  turns it off). Deferred (decided with the user 2027-01-02): HDR. It needs the
  compositor to output HDR with SDR apps mapped in, the Wayland colour-management
  protocol (not in Smithay 0.7), and Proton's Wayland mode for games (X11 has no HDR);
  Blaze's screens are HDR400, where it gains little. Revisit with better screens or once
  Smithay has colour management. Lowest priority, left for now (decided with the user 2027-01-02): tearing
  for games that ask. It needs async page flips (a Smithay patch), the wp-tearing-control
  protocol, and xwayland-satellite forwarding it for X11 games, and with VRR on (Blaze's
  screens) it only helps above the screen's refresh rate; worth revisiting if Smithay
  gains it upstream. Gamescope stays available as an optional wrapper for one game
  (FSR, a frame cap).
- **Game mode (Spark; not Blaze, decided 2026-12-17: Blaze is a desktop for gaming and every day):** a Gamescope
  session owns the screen (like SteamOS) and runs Brasa's own launcher full screen.
  HDR and VRR work fully there from day one, independent of our compositor. Done
  2026-12-17, with Steam (`-gamepadui -steamos3`) standing in for the launcher:
  `brasa-game-mode` in `modules/desktop/gaming.nix`, chosen on the login screen
  (`brasa.loginSessions`, `ui/login/src/sessions.rs`). Switching: the Game mode app
  on the desktop and Steam's "Switch to Desktop" each remember the other session and
  end this one, so the login screen comes back with it picked (a password is asked
  each time; switching without one would need greetd to log in without it). When the
  launcher exists, it replaces `brasa.gaming.gameMode.launcher` and needs its own
  way back to the desktop. Off everywhere (`brasa.gaming.gameMode.enable`) until
  Spark turns it on. Decided for Spark (2026-12-17): switching between game mode
  and the desktop asks for no password, as on SteamOS (planned: the session being
  left gives a single-use pass that logs the same person straight into the other
  session within seconds; a stranger at the login screen gets nothing from it).

**Brasa in-game overlay:** possible in both modes. Nested, it is just one of our shell
surfaces above the Gamescope window. In a Gamescope session (game mode), it uses Gamescope's
external-overlay hook (a window flagged as an overlay is drawn above the game; HHD's
in-game menu on Bazzite works this way), so it must be an X11 window (iced can do that),
and our launcher or input layer must hand controller focus to and from the overlay, the
job Steam does on the Deck. It is a separate window, not code injected into the game, so
it shouldn't upset anti-cheat. Details are from memory of how Gamescope and HHD work:
confirm against their current code before building.

## Rules that still apply

- Test only in the VM (`./vm.sh`); never write to physical disks, never touch files
  outside this repo.
- Cargo via `./cargo.sh` (output in the `brasa-cargo` volume, never in the repo); Nix via
  `./nix.sh`; don't run `nix-collect-garbage` through `nix.sh`.
- Look: glass by tint and shadow, no decorative outlines; per-icon status menus, no
  control centre; take inspiration from macOS and KDE but never copy their names
  ("App Store", "Focus", "Control Centre"). Colours are defaults users will customise,
  so keep them in Kindling's tokens.
- Gaming features wait; this is a Linux desktop first.
- Every change updates README and CHANGELOG. Commit only when asked.
