# Brasa Settings: hand-off

Step 4 of [replacing-plasma.md](replacing-plasma.md). Brasa needs its own Settings app,
built from Kindling, to replace KDE's System Settings and the interim tools the bar
opens now (`nm-connection-editor`, `pavucontrol`, `blueman-manager`). This page is the
starting brief for the session that builds it. Read it together with the README and
`replacing-plasma.md`.

## What already exists to connect to

| Area | Where it lives | How Settings drives it |
|---|---|---|
| Settings file | `ui/config` (`brasa-config`): `~/.config/brasa/settings.toml` with `[idle]` and `[[display]]` | Read with `brasa_config::load_from`, write with `save_to` (writes a temporary file, then renames it). The compositor notices within half a second. |
| Displays, live | Compositor speaks wlr-output-management v4 (`ui/compositor/src/output_management.rs`) | A Wayland client: list the screens (mode, position, scale, on/off, make, model, serial), `test`, then `apply`. Changes made this way aren't saved. Settings also writes the `[[display]]` entry, keyed by "make model serial" (else the connector name), so the arrangement survives a restart or re-plug. |
| Lock and screens off | `[idle]` `lock_after`, `screen_off_after`, `screen_off_when_locked` (seconds, 0 = never) | Write the file; nothing else is needed. |
| Network, Bluetooth, sound, power, battery | `ui/services` (`brasa-services`): NetworkManager, BlueZ, wpctl, UPower, power-profiles-daemon, logind | Use the same modules the bar uses (`watch()` stream plus async actions). `brasa-status` runs the same actions from a terminal. |
| Appearance | `KINDLING_MODE` environment variable (dark or light), the Nix option `brasa.compositor.theme`, and the settings portal (`ui/services/src/portal.rs`) | **Not in the file yet.** Add an `[appearance]` section (mode; accent later), then make the compositor, the panels, Kindling apps and `brasa-portal` read it instead of the environment variable. The portal should also send `SettingChanged`. |
| About | `brasa_services::system::about()` | Reuse it. |

Entry points to switch over once Settings exists: the `SETTINGS`, `NETWORK_SETTINGS`,
`SOUND_SETTINGS` and `BLUETOOTH_SETTINGS` constants in `ui/panel-test/src/main.rs`.
They currently try `systemsettings` first, then the interim tool.

## Suggested shape (to confirm with the user)

- A new crate, `ui/settings` (binary `brasa-settings`), as an iced window app in the
  Kindling style: a sidebar of pages and a content area. It works in both dark and
  light mode and in every size mode. Look at the gallery (`kindling-gallery`) for the
  components.
- First pages, in this order, since they use pieces already built and tested:
  1. **Displays.** An arrangement picture of the screens, and for each screen:
     resolution and refresh, scale, on/off. Apply through wlr-output-management, then
     save to the file. Offer a "keep these settings?" countdown that reverts on its
     own, the standard safety net for a mode change that leaves the screen black.
  2. **Lock & screen.** The three idle times.
  3. **Appearance.** Dark/light first, which means moving the mode into the file (see
     the table above). Then the accent colour and the wallpaper.
  4. **Network, Bluetooth, Sound.** Fuller versions of the bar's menus, over
     `brasa-services`.
  5. Later: users, keyboard and mouse, default apps, updates, power, About.
- Page names need to be Brasa's own (never Apple's or KDE's).

## Rules that carry over (from the user)

- Test only in the VM (`./vm.sh`). Never write to physical disks or touch files
  outside this repo.
- Cargo only through `./cargo.sh`; Nix only through `./nix.sh` (never
  `nix-collect-garbage` through it).
- Every change updates the README and the CHANGELOG.
- Colours come from Kindling's tokens. No decorative outlines. Keep visual changes
  narrow (change only what was asked). One status menu per icon. Gaming waits.
- Use Brasa's own stack (Kindling, iced), not GNOME or KDE components.
- Commit only when asked, as `git -c user.name="Alec" -c user.email=...` with the
  co-author trailer. Don't push. Downloading files needs explicit permission. Adding
  crates through cargo has been fine.

## Testing in the VM

- `BRASA_VM_HOST=desktop-brasa BRASA_VM_SCREENS=2 ./vm.sh start` boots the Brasa
  session with two screens. Then run
  `BRASA_VNC_PORT=5901 python3 tools/vnc-input.py resize 1280 800`, because QEMU leaves
  the second output off until a viewer asks it for a size.
- Use `BRASA_VM_SCREEN=2 ./vm.sh shot` to capture the second screen. The pointer
  can't reach screen 2 (QEMU ties the tablet to the first screen), so test screen 2 by
  turning screen 1 off.
- `wlr-randr` is installed in the test VM to compare against.
- `tools/vnc-input.py` clicks and types. The test login is `brasa`.
- Logs: `journalctl -t brasa-compositor`. Frames over 50 ms are logged as "slow frame".

## Known gaps nearby

- After restarting, panels stay on whichever screen they came back on.
- Windows aren't resized to fit when a larger scale makes the screen's usable area
  smaller.
- Two identical screens without serial numbers share one saved entry.
- Rotation isn't supported (wlr-output-management requests for it are refused).
- oo7 would ask for the keyring password with its own prompt if it differs from the
  login password; Brasa has no prompt of its own for that yet.
