# Replacing Plasma with Brasa's own desktop

The plan for retiring KDE Plasma, the interim desktop (`modules/desktop/session.nix`),
in favour of Brasa's compositor and Kindling shell on Blaze and Forge. Written
2026-12-09; update it as pieces land. Design background is in the design doc
("Desktop shell", "Kindling foundations", "Installer").

## What Plasma does for us today

| Area | Plasma piece | What Brasa needs | State (2026-12-09) |
|---|---|---|---|
| Compositor | KWin | Smithay compositor: window management, multi-monitor, scaling, XWayland (Steam, older apps), layer-shell (bar, dock), session lock, screen capture, VRR/HDR for Blaze | Not started |
| Shell | Plasma panel | Menu bar with app menus, dock, wallpaper layer, launcher/app grid, window switcher, workspaces, volume/brightness OSD, shortcuts | Bar, dock and status menus exist as a test (`ui/panel-test`, `ui/kindling/src/shell.rs`) with placeholder data |
| Status menus | Plasma applets | Live data: NetworkManager, BlueZ, PipeWire/WirePlumber (sound), UPower (battery), MPRIS (media), a notification daemon (`org.freedesktop.Notifications`) | Menus drawn; only the wired link state and hardware detection (`hardware.rs`) are real |
| Login and session | SDDM, KWallet, polkit agent | Login screen (greetd + a Kindling greeter), lock screen, secrets keyring, polkit agent, XDG portals (file chooser, screen share), session start via systemd user units | Not started |
| Settings | System Settings | Brasa Settings: display, network, Bluetooth, sound, appearance (theme, accent, wallpaper), users, power, keyboard/mouse, default apps, updates | Not started |
| Core apps | Dolphin, Konsole, Kate, Gwenview, Ark, Discover | Files, terminal, editor, image viewer, archives, system monitor | Open: suggestion is the COSMIC apps (built on iced, so they match Kindling), our own only where it matters |
| Third-party look | Breeze | GTK and Qt themes generated from Kindling's tokens, cursor and app icon themes | Not started |
| Leftovers | — | Replace the Plasma-only first-login wallpaper setter (`plasma-apply-wallpaperimage`); privacy audit of outbound connections (deferred until Plasma is gone) | Waiting |

## Order

1. **Compositor** (own session, `ui/compositor` or similar). The long pole and the
   blocker for removing Plasma. First milestone: a kiosk-mode compositor every edition
   can share, then the desktop features above. Done when the plain desktop test VM can
   log straight into it and run a terminal, a browser and the Kindling bar and dock.
2. **Status menus on real services**, in parallel with 1. They are layer-shell clients,
   so they run and can be tested on Plasma in the VM now. Includes the notification
   daemon. Keep icons hardware-aware (Bluetooth, Wi-Fi, wired only when the hardware
   exists).
3. **Login, lock and session start.** With 1 and 2 done, add a Plasma-free test config
   (e.g. `hosts/desktop-kindling`) and boot it in the VM.
4. **Settings app**, then GTK/Qt theming and the core app choices.
5. **Remove Plasma** from `modules/desktop/` once the Plasma-free VM is usable day to
   day. Blaze keeps Plasma until gaming (Steam, Gamescope, VRR) works on our compositor.
   Then the privacy pass.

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
