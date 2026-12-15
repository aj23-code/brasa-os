# Brasa

A personal gaming OS family on NixOS. The Arch/mkosi prototype has been removed.

Design doc: https://claude.ai/artifact/SJYxMwU6tfmhRbZJnBw8mc

Next: replacing Plasma with Brasa's own compositor and Kindling shell. The plan, with what Plasma still does for us and the order to replace it, is in [docs/replacing-plasma.md](docs/replacing-plasma.md). The Settings app (`ui/settings`, see "Brasa Settings" below) has its first pages, Displays and Screen lock; its brief is [docs/settings-app.md](docs/settings-app.md). The compositor's first version runs in the test VM (`BRASA_VM_HOST=desktop-brasa ./vm.sh start`, see "Brasa compositor" below).

## Direction

- **Base:** NixOS, every device defined in this repo, pinned by `flake.lock` to a tested `nixos-unstable` commit.
- **Editions:** Blaze and Forge are the same Brasa desktop OS (`modules/desktop/`), with switches: Blaze turns gaming on (`brasa.gaming.enable`) and adds AMD drivers; Forge will turn developer tools on (`brasa.dev.enable`). One PC can be both. Spark (ROG Ally X; the docked Spark is the living-room device) shares the base but gets the controller-first shell. Hearth is dropped. Right now the work is the plain Linux desktop; gaming pieces come later.
- **Desktop (one repo, built in a later session):** one custom compositor (Rust, Smithay) with separate shells on top, not a desktop stripped down for the handheld. Order: Blaze on Plasma as the interim desktop (now), then a kiosk-mode compositor shared by every edition, then the desktop shell for Blaze and Forge, then the controller-first game shell for Spark. Everything lives in this repo. Brasa only runs in a VM so far.
- **Desktop shell design (design doc, "Desktop shell"):** floating windows with a dock and a Mac-inspired glass menu bar on Blaze and Forge (Brasa menu, the active app's name and its menus where the app exports them, tray and status icons each with their own menu, search, clock); Spark and couch mode keep a floating status pill. Scrolling columns are a per-workspace option. Glass panels in the coal and ember palette, a nod to Liquid Glass, drawn by the compositor and skipped while a full-screen game runs. The launcher is a separate app in this repo (a window, full screen for couch mode, the whole interface on Spark), and it shares the `kindling` UI library with the shell. Kindling is our layer on upstream iced (chosen over Slint, GTK4, Tauri and Xilem); a thin patch set on a pinned iced release only if ever needed. Kindling foundations: dark and light themes; components for mouse and keyboard, controller on a TV, and handheld; Inter for interface text and Space Grotesk for large headings, the boot wordmark and launcher titles; Phosphor icons (MIT) plus a few custom symbols. Kindling is designed in full before any shell ships. User customization of look and layout comes later.
- **Handheld:** custom launcher with Steam as a shortcut inside it, plus our own input layer (planned on HHD) instead of Steam Input.
- **Installer (being designed, design doc "Installer"):** one Brasa installer for every edition: pick Blaze, Forge or Spark (coming later) and it writes those switches into the new machine's config. A Kindling app on a small ISO (~1.5 GB) that boots straight into it on the `cage` kiosk compositor; packages download during the install. Disk options: erase, install alongside (with safety checks: filesystem check, refuses BitLocker or hibernated Windows, never shrinks below used space), or free space; disk encryption offered, off by default; partitioning with `sfdisk` and the standard filesystem tools. Code in `ui/installer`, ISO in `hosts/installer`; tested only in the VM (`./vm.sh install-test`). Until it has been tried on real hardware, installs are manual (see below).
- **Save store (optional):** a separate server executable, deployable on Unraid, another NAS or a VPS. Without it, cloud saves are off and saves stay on the client. Unraid stays Unraid and is not part of this repo.

## Layout

```
flake.nix                 inputs; nixosConfigurations desktop, blaze, installer, installer-test (and local on an installed PC); the brasa-ui package
keys.nix                  SSH public keys, used only when brasa.ssh.enable is set
modules/desktop/          the Brasa desktop OS, shared by Blaze and Forge:
  default.nix             imports the parts below; lists the switches
  base.nix                user, NetworkManager, graphics, Avahi, PipeWire, locale
  boot.nix                boot animation (Brasa only), quiet boot, hidden boot menu
  session.nix             interim desktop session (KDE Plasma on Wayland); replaced by our own shell later
  brasa-session.nix       brasa.session = "brasa": Brasa's own compositor instead of Plasma (greetd login for now)
  ssh.nix                 optional key-only SSH (brasa.ssh.enable, off by default)
  gaming.nix              brasa.gaming.enable: Steam, Gamescope (HDR, VRR), GameMode, MangoHud
  dev.nix                 brasa.dev.enable: developer tools (starting set)
modules/hardware/amd.nix  RDNA 4 / Ryzen: latest kernel, amdgpu in initrd, firmware, microcode
modules/vm-test.nix       test VM only: VM sizing, test password, autologin, Kindling test panels
hosts/desktop/            the plain desktop (no gaming, no dev tools): what the shell is designed and tested on
hosts/desktop-brasa/      the plain desktop on Brasa's own compositor instead of Plasma (test VM)
hosts/blaze/              Blaze: desktop + gaming + AMD
hosts/installer/          the installer ISO: boots straight into the installer on cage (no Plasma)
hosts/*/hardware.nix      PLACEHOLDER filesystems; replace Blaze's on the real machine
assets/branding/          OS logo: the coal hexagon mark (first draft; wordmark and edition tag to come)
assets/wallpapers/        six wallpapers, each a dark + light pair: Hearth/Daybreak (identity, SVG), Ember Orb
                          (3D render, JPEG), Glassfield, Contour, Halo, Afterglow (SVG)
assets/grub/              the installer ISO's boot menu theme
pkgs/plymouth-brasa.nix   builds the Plymouth theme from assets/plymouth/
pkgs/brasa-wallpapers.nix makes each wallpaper for every screen shape (one KDE wallpaper package each)
tools/render_wallpapers.py Blender script for the 3D wallpaper (Ember Orb); see its header to re-render
tools/gen_wallpapers.py   generates the abstract SVG wallpapers (edit it, not the SVGs)
tools/vnc-input.py        clicks, scrolls and types in the test VM over VNC (`tools/vnc-input.py click 20 14 scroll 600 400 5 type hello key Return`)
pkgs/grub-theme-brasa.nix builds the ISO's GRUB theme
ui/                       Rust workspace for Brasa's own UI (iced 0.14)
ui/kindling/              Kindling, the shared UI library: colour and glass tokens (dark + light), type scale,
                          spacing, radii, size modes (desk, handheld, couch), icons and motion, all tested;
                          widgets, logo
ui/kindling/icons/phosphor/  vendored Phosphor icons (MIT, LICENSE inside): regular, bold, fill
ui/installer/             the Brasa installer: screens, disk probing, install plans, alongside safety checks (tested)
ui/compositor/            brasa-compositor, Brasa's Wayland compositor (Smithay): kiosk and desktop modes, Kindling title bars,
                          shadows, rounded corners and wallpaper; DRM/libinput or nested (see "Brasa compositor" below)
ui/services/              brasa-services: live system state for the shell's status menus (NetworkManager, BlueZ,
                          PipeWire via wpctl, UPower, power profiles, MPRIS, logind) and their actions; brasa-status CLI;
                          Brasa's notification server (org.freedesktop.Notifications) and Bluetooth pairing agent;
                          brasa-portal (settings portal), brasa-lockd (starts the lock screen when the session locks) and
                          brasa-polkit-agent (polkit agent: starts the admin prompt)
ui/config/                brasa-config: Brasa's settings file (~/.config/brasa/settings.toml): idle times, display arrangements
ui/login/                 brasa-lock (lock screen: session lock, PAM), brasa-greeter (login screen on greetd) and
                          brasa-admin-prompt (password for administrator rights, through polkit's helper), one Kindling look
ui/panel-test/            throwaway test: menu bar, dock and notification popups as layer-shell panels (pill for Spark kept), and kindling-gallery,
                          a window showing every component in both themes (VM only)
pkgs/brasa-ui.nix         builds the ui/ workspace: installer, compositor, test panel, gallery (bundles Inter and Space Grotesk)
nix.sh                    runs nix in a Podman container (nothing installed on this machine)
cargo.sh                  runs cargo for ui/ in the container; build output in the Podman volume brasa-cargo
vm.sh                     boots a test VM (plain desktop by default, BRASA_VM_HOST=blaze for Blaze) with VNC and screenshots
deploy.sh, tools/         recomp deploy + Steam shortcut tool, carried over (to be retargeted at the launcher)
```
Blaze targets the Ryzen 5 7600X, 32 GB DDR5, RX 9070 XT, 2 TB NVMe. NVIDIA is out of scope for now.

## Check the configuration

```bash
./nix.sh flake check path:. --no-build
```

This evaluates the whole configuration without building or touching any disk. It needs Podman. The first run pulls the `nixos/nix` image and nixpkgs; the nix store lives in the Podman volume `brasa-nix` (`podman volume rm brasa-nix` to remove it). The `path:.` form is used so untracked files are visible to nix.

Status: evaluates cleanly and the full system builds (`./nix.sh build 'path:.#nixosConfigurations.blaze.config.system.build.toplevel' --no-link`, kernel 7.3.7, about 12.5 GB in the `brasa-nix` volume). Boots in a QEMU VM headless (`./nix.sh --sh '...'`, see CHANGELOG): reaches the Graphical Interface target and the Plasma/SDDM login screen. VM-only: store shipped as a disk image because virtiofsd can't run in rootless Podman; `register-nix-paths.service` fails in that VM. Not booted on real hardware.

## Kindling test panel

A throwaway test of Kindling on iced: the menu bar across the top (Brasa menu, the focused app's name, status icons, clock) and a dock at the bottom, drawn as layer-shell panels on Plasma. The app name is plain text: the focused window's app, by its desktop file's name (else its app id, else its title), from the compositor's window list, or "Desktop" when no window has focus (Linux apps rarely export menus to the bar, so it has none). The Brasa mark opens the Brasa menu: About Brasa (version, computer name, processor, memory), Settings, Sleep, and Restart, Shut down and Log out, which ask first (through systemd-logind; items logind doesn't allow are greyed, and Lock screen stays greyed until Brasa has a lock screen). The clock opens a calendar (Monday first, today in ember, months back and forward). The Bluetooth, wired network, Wi-Fi, sound and notification icons each open their own menu, with live system state from `ui/services` (NetworkManager, BlueZ, PipeWire, UPower, MPRIS): Wi-Fi networks to join, the wired link, Bluetooth devices, volume, outputs and microphones with what is playing, and a battery menu on machines with one. Joining a secured Wi-Fi network that isn't saved asks for its password right in the menu (the bar takes the keyboard while the field shows; Enter joins, Escape cancels); a wrong password says so and asks again, and nothing is saved until it connects. WPA3-only networks work the same way; enterprise and WEP networks open the network settings. The Bluetooth menu looks for nearby devices while it is open and pairs with one when clicked, then trusts and connects it; the bar is BlueZ's pairing agent, so a code to confirm ("Check that it shows 123456") or a passkey to type on a keyboard appears in the menu (it opens by itself when a device asks). `brasa-status` prints the same state and runs the same actions from a terminal (`brasa-status join "Brasa Test"`, `brasa-status volume 50`). In the Brasa test VM, simulated Wi-Fi broadcasts two test networks, "Brasa Test" (open) and "Brasa Secure" (password `brasa-test-wifi`), and a virtual sound card gives the sound menu a real output. Bluetooth, wired and Wi-Fi icons only show when `/sys` reports that hardware (`ui/panel-test/src/hardware.rs`, checked every second); the VM has a wired card only. The VM can be clicked: connect a VNC viewer, or script it with `tools/vnc-input.py` (it speaks just enough of VNC to send clicks and keys; the Brasa test VM turns off QEMU's VMware mouse so the pointer goes through the USB tablet). To see every menu without clicking, boot with `BRASA_VM_KERNEL_PARAMS=kindling.demo=5 ./vm.sh restart`: the bar then shows all status icons and opens each menu in turn for 5 seconds, so `./vm.sh shots` can capture them (`KINDLING_BAR_DEMO=5` does the same outside the VM).

`kindling-panel-test notifications` is Brasa's notification server (`org.freedesktop.Notifications`, in `ui/services/src/notifications.rs`) with its popups: each notification appears as a regular-glass card at the top right under the bar, with the app's icon (or the picture it sent), app name, title, text and its action buttons. A popup stays 6 seconds (or as long as the app asks; critical ones until closed) and waits while the pointer is over it; clicking it opens it in its app (the app's default action), its close button dismisses it. Once a popup leaves, the notification stays in the bell menu, which lists the newest three with their times, dismisses one or clears all, and has the do not disturb switch: while on, only critical notifications pop up (the bell becomes a moon) and the rest wait in the menu. Body markup is removed (Brasa doesn't advertise it); pictures sent as pixels are accepted up to 512 px. The bar reads the list from the server over D-Bus (`/org/brasa/Notifications`, `org.brasa.Notifications1`). If another notification server holds the name (Plasma's), the popups part does nothing. Try it in the Brasa test VM with `notify-send "Hello" "From the terminal"` (add `-u critical`, or `-A open=Open` for a button). `kindling-panel-test pill` still draws the Spark/couch status pill. The dock sits above Plasma's own panel. It is an open shelf of clear glass with each installed app's real icon on it (read from its .desktop file and the icon theme), a dot under running apps and a small grow on hover; the launcher placeholder and Steam were removed for now (gaming pieces come later). The glass is a translucent tint with no outline; on Plasma that is all, while Brasa's compositor blurs what is behind it (see "Brasa compositor"). In the Brasa session the dock also lists apps that have windows open (pinned or not), takes its running dots from the compositor's window list, and brings a running app's window to the front, or back from minimised, when clicked. Set `KINDLING_MODE=light` to try the light theme, and `KINDLING_SIZE=handheld` or `couch` to try the larger size modes.

Kindling's colours and glass strengths are tokens in `ui/kindling/src/tokens.rs`. Its tests check every text pairing against WCAG contrast (4.5:1 text, 3:1 indicators), including text on glass over a black-to-white backdrop (solid glass as is; liquid glass after the compositor's toning, where secondary text on regular glass is held to 3:1 instead of 4.5:1 so more shows through); they run in every nix build of the panel, so a colour change that hurts readability fails the build. `ui/kindling/src/metrics.rs` holds the type scale (Inter, and Space Grotesk at 20 px and up), the 4 px spacing grid, corner radii and the three size modes; its tests check the scale order, minimum target sizes and the grid. `ui/kindling/src/icons.rs` lists the vendored Phosphor icons (from `@phosphor-icons/core` 2.1.1); a test checks each is a plain SVG that can be recoloured. The dock tiles and pill now use them. `ui/kindling/src/motion.rs` holds the motion tokens: durations (90 to 480 ms), curves, three spring presets, the named transitions, reduce-motion crossfades and a velocity-keeping spring for gestures; its tests check exits are faster than entrances, nothing outlasts 480 ms and gesture springs settle at 60, 144 and 240 Hz. `ui/kindling/src/components.rs` holds the basic components (buttons, toggle, checkbox, radio, sliders, segmented control, text field, list rows, menus), each taking a `Look` (theme plus size mode); its tests check button states differ, labels pass contrast on every surface and controls hit each mode's height. The VM also opens `kindling-gallery`, which shows them all side by side in dark and light (`KINDLING_SIZE` applies).

It is in the VM only. The VM logs in automatically and starts both panels (`/etc/xdg/autostart/kindling-*.desktop`); a real install gets neither the panel nor autologin.

```bash
./nix.sh build 'path:.#brasa-ui' --no-link   # build the UI programs on their own
```

For quick checks while editing, `cargo.sh` runs cargo in the Nix container; its build output lives in the Podman volume `brasa-cargo`, not in the repo (nix copies the whole repo into its store on every evaluation, so build output must stay out of it):

```bash
./cargo.sh check
./cargo.sh test
```

`cargo.sh` runs in the flake's dev shell (`devShells.default`), which adds the system libraries the compositor links (udev, libinput, libseat, GBM, DRM).

Known pin: `ui/Cargo.lock` holds `winit-core` and `winit-common` at `0.31.0-beta.2`, because `iced_layershell` 0.17.1 does not build against beta.4 (a new key-code variant). Drop the pin (`cargo update`) once `iced_layershell` supports it.

## Brasa compositor

`brasa-compositor` (`ui/compositor`) is Brasa's own Wayland compositor, built on Smithay, the first step in replacing Plasma (plan: [docs/replacing-plasma.md](docs/replacing-plasma.md)). It is one compositor for every edition with two modes: **desktop** (Blaze, Forge: floating windows with Kindling title bars) and **kiosk** (`--kiosk`: every window fills the screen; meant for the installer and Spark). The bar, dock and other shell pieces stay separate Kindling programs drawn as layer-shell panels.

```bash
BRASA_VM_HOST=desktop-brasa ./vm.sh start   # boots straight into the Brasa session: test bar, dock and a terminal
BRASA_VM_HOST=desktop-brasa BRASA_VM_SCREENS=2 ./vm.sh start   # the same with two screens (VNC ports 5900 and 5901;
                                             # BRASA_VM_SCREEN=2 ./vm.sh shot captures the second)
./vm.sh log | grep brasa-compositor         # its log (the VM copies the journal to the serial console)
```

Its look comes from Kindling's tokens, so it follows the same palette as the panels and apps: `KINDLING_MODE=dark|light` (the session sets it from `brasa.compositor.theme`), the Brasa wallpaper package (`BRASA_WALLPAPER`, a folder in KDE layout or one image), rounded windows with soft shadows and no outlines, and title bars in the panel colour with Inter titles and round buttons for apps that let the compositor draw them (the Kindling apps, foot, Qt apps). Apps that draw their own (Firefox, GTK) keep theirs and get the rounded corners and shadow when they draw no shadow of their own; they ask Brasa's settings portal (the session sets `GTK_USE_PORTAL=1` so GTK 3 apps do too; `brasa-portal`, `ui/services/src/portal.rs`), which answers from Kindling: minimise, maximise and close, dark or light, and the ember accent, so every window has all three buttons and apps like Firefox follow Brasa's theme (GTK's settings.ini carries the button layout as a fallback). The session runs as the systemd user target `brasa-session.target` (bound to `graphical-session.target`), started once the compositor is up, so the portals and other display services start with it.

**Core apps:** COSMIC Files (which also opens and makes archives), COSMIC Terminal (Super+Enter, `BRASA_TERMINAL=cosmic-term` in the session), COSMIC Text Editor, COSMIC Media Player and Mission Center, set as the defaults for folders, text, music and videos (`xdg.mime.defaultApplications`); web pages and PDFs open in Firefox. Pictures open in Brasa's own Image Viewer (below). The dock pins Files, Terminal, Firefox, the Store and Brasa Settings. Brasa's apps and COSMIC's Files and Store wear Brasa's own icons (`assets/icons/apps`: a coal tile with the symbol in the ember-to-amber gradient, each using the Brasa hexagon), installed by brasa-ui into the hicolor theme; the session gives Files and Store copies of their app entries pointing at them. foot is no longer installed.

**Image Viewer** (`brasa-viewer`, `ui/viewer`): Brasa's picture viewer in Kindling's look, the default for pictures. It opens the picture it is given (or a file chooser), fitted to the window (small pictures at actual size), and the other pictures in the same folder in reading order (2 before 10) with the arrows on either side or Left and Right. Zoom with the wheel (around the pointer), the toolbar or + and -, from 2% to 3200%; the percentage switches between fitting and actual size, as does a double-click, 0 fits and 1 is actual size; close up, pixels show sharp rather than blurred. Drag to move around a picture larger than the window. Rotate left or right (the view only; the file is unchanged; R turns right). Full screen with the toolbar, F11 or F, Escape to leave. Pictures are decoded off the window's thread by the image crate (JPEG, PNG, WebP, GIF's first frame, BMP, TIFF, ICO, TGA, QOI, PNM) and turned the way the camera recorded them. The toolbar shows "7 of 9" and the picture's size. It follows the look chosen in Settings.

**Installing apps:** the COSMIC Store, with Flatpak and Flathub (`services.flatpak.enable`). `brasa-flathub.service` adds Flathub as a system-wide source once there is a network (trying again every 30 seconds until it works), so installed apps are shared by everyone on the computer; administrators install without a password (Flatpak's own polkit rule) and others are asked through the admin prompt. Flatpak apps run sandboxed and see their own settings folders, so the same service lets every Flatpak app read the folders Brasa writes its look into, read-only: `gtk-3.0`, `gtk-4.0`, `cosmic`, `kdeglobals`, `color-schemes`, `qt5ct`, `qt6ct`, and talk to the COSMIC settings-change service. Dark/light and the accent reach them through the portal. Known gap: GTK 3 apps from Flathub can't use Brasa's GTK 3 theme (it builds on the system's adw-gtk3, outside the sandbox) and fall back to Adwaita in the right mode. Flathub apps update through the Store, separately from the system. The service also fetches Flathub's list of apps, which the Store can't fetch into the system-wide folder itself, and `brasa-flathub-refresh` fetches it again daily.

**Other toolkits' apps** match Brasa's look. `brasa-portal` starts with the session (`brasa-portal.service`) and writes Kindling's colours for them (`ui/kindling/src/app_themes.rs` makes the text, `ui/services/src/app_themes.rs` writes it), again whenever the look changes in Settings:
- **GTK 3** (and GTK 4 apps without libadwaita): a theme of its own, `~/.local/share/themes/Brasa-<mode>-<accent>`, which is adw-gtk3 (`pkgs.adw-gtk3`) with Kindling's colours on top. The portal names it as the GTK theme (`org.gnome.desktop.interface gtk-theme`, with Adwaita icons, the session's pointer and Inter 10.5), so open GTK 3 apps switch to the new one straight away.
- **libadwaita apps:** `~/.config/gtk-4.0/gtk.css`, Kindling's colours for both modes. Open apps switch between dark and light straight away; a new accent colour shows when they next start (GTK reads the file once, and libadwaita's own live accent can only be one of its nine colours).
- **Qt 5 and 6:** qt5ct and qt6ct (`qt.platformTheme = "qt5ct"`, so `QT_QPA_PLATFORMTHEME=qt5ct`) with the Fusion style, a `brasa` colour scheme from Kindling's tokens, Inter, the monospace font for code, Adwaita icons and the portal's file dialogs. Open Qt apps follow changes straight away.
- **KDE apps** (Qt apps that add KDE's own colour scheme: Dolphin, Kate, Okular and the like): the colour scheme "Brasa", in `~/.config/kdeglobals` (only its colour groups and scheme name; KDE's other settings there are kept) and `~/.local/share/color-schemes/Brasa.colors`. Outside Plasma a KDE app takes its scheme from `[UiSettings] ColorScheme` (else it picks KDE's Breeze), so Brasa sets that too; a scheme chosen in a KDE app's own menu is saved in that app's settings and still wins. KDE apps read it as they start, so open ones show a new look once restarted.
- **COSMIC apps** (Brasa's core apps): COSMIC's own dark and light themes, named "Brasa", in `~/.config/cosmic/com.system76.CosmicTheme.*`. `brasa-cosmic-theme` (`ui/cosmic-theme`, its own small project because COSMIC's theme library brings System76's copy of iced, which can't share a lockfile with the crates.io iced Brasa uses) runs COSMIC's theme builder on Kindling's surfaces, text, accent, status colours and corner radii, so every shade is worked out the way COSMIC's own settings would. COSMIC apps don't watch their settings files themselves: they ask COSMIC's settings daemon (`com.system76.CosmicSettingsDaemon`), so brasa-portal answers its `WatchConfig` and `WatchState` and sends `Changed` for files that change (checked once a second), and open COSMIC apps switch straight away. A theme chosen in COSMIC's own settings (another name) is left alone.

A file someone edits themselves is left alone: Brasa only replaces files that still carry its "Written by brasa-portal" line (qt5ct and qt6ct drop it when they save). The test VM has `gtk3-widget-factory`, `gtk4-widget-factory` and `adwaita-1-demo` to look at them.

Shortcuts (Super is the Windows key): Super+Enter terminal (`BRASA_TERMINAL`, default foot), Super+L lock, Super+Q or Alt+F4 close, Super+Tab next window, Super+Up/Down maximise/restore, Super+M minimise, Super+F full screen, Super+drag move, Super+right-drag resize, Ctrl+Alt+F1..F12 consoles, Ctrl+Alt+Backspace quit (ends the session). Kiosk mode keeps only the last two. Title bars: drag to move, double-click to maximise, buttons to minimise, maximise and close; window edges resize.

**Lock and login:** the compositor speaks ext-session-lock-v1. While locked it draws only the lock screen's surfaces and gives them all input (shortcuts too, except console switching and Ctrl+Alt+Backspace); if the lock screen dies while locked, the screens stay blank and locked and the compositor starts it again (`BRASA_LOCKER`, default `brasa-lock`). `brasa-lock` (`ui/login`) shows the wallpaper, the time and date, and a card with the person's initial, name and a password field, on every screen; it checks the password with PAM (service `brasa-lock`) and unlocks. `brasa-lockd` (started with the session) starts it whenever logind says the session should lock: the Brasa menu's Lock screen, Super+L (both go through `loginctl lock-session`) and before sleep, which waits (a logind delay inhibitor) until the lock screen is up. Login is greetd running `brasa-greeter` inside the compositor's kiosk mode: the same look, a choice of person when there are several, and greetd starts `brasa-session` after the password; Sleep, Restart and Shut Down sit at its bottom right (through logind, allowed for the person at the computer). The test VM still logs straight in at boot; Log out shows the login screen. The bar runs outside the login session (as a systemd user service), so it reaches its session through logind's "auto"; when a session ends, `brasa-session` stops the panels' `brasa-session.target` after the compositor exits.

**Settings file:** `~/.config/brasa/settings.toml` (new crate `ui/config`, `brasa-config`) holds the settings the compositor follows; Brasa's Settings app will write it. The compositor reads it at start and again within half a second of it changing; anything missing takes its default and a broken file is reported in the log and ignored. So far: `[idle]` times and `[[display]]` arrangements (the crate's docs show every key).

**Idle:** after 5 minutes without keyboard, pointer or touch input the compositor locks the session through `loginctl lock-session`, like Super+L; the screens turn off after 10 minutes, or 1 minute once locked (DPMS: the display controllers are switched off), and any input turns them on again. The times are `lock_after`, `screen_off_after` and `screen_off_when_locked` under `[idle]` (seconds, 0 never); `BRASA_LOCK_AFTER` overrides the lock time. Apps showing a video keep everything awake with the idle-inhibit protocol, while their window is on screen.

Absolute pointer devices (a tablet, the VM's pointer, the nested window) map onto the screen at the top left of the layout, so they stay on the same screen when another is turned off and on again. Windows on a screen that is turned off move to one still on.

**Displays:** each screen is known by its make, model and serial number from its EDID (else its connector), so its arrangement follows it to any port. A newly connected screen gets its saved `[[display]]` entry (on or off, mode, position, scale), else its preferred mode to the right of the others, 2x on high-density screens; editing the file rearranges connected screens straight away. While running, display tools change screens through wlr-output-management (`wlr-randr` in the test VM, Brasa's Settings later): mode, position, scale (fractional allowed, 0.5 to 4), on and off, with `test` to check first; turning off the last screen and rotation are refused. Changes made that way aren't saved; saving is the Settings app's job. The shell's panels (`brasa.compositor.panels`: the test bar, dock and notification popups) run as systemd user services with the session (`brasa-panel-0`, ...) and start again if they exit, so a panel whose screen is turned off or unplugged comes back on another screen.

**Administrator rights:** when an app needs them (`pkexec`, system settings, installing system software), polkitd asks the session's agent, `brasa-polkit-agent` (started with the session), which starts `brasa-admin-prompt` (`BRASA_ADMIN_PROMPT`): a card in the middle of the screen holding the keyboard, with the app's reason, a choice of person when several may approve, and a password field. It checks the password through polkit's own helper (`/run/polkit/agent-helper.socket`), so it never needs privileges itself; Escape or Cancel refuses, a wrong password can be retried.

**Saved passwords:** the Secret Service (what browsers, mail apps and Wi-Fi tools store passwords in) is oo7's keyring, a Rust implementation (`services.oo7`), unlocked with the login password as the person logs in on the login screen (`pam_oo7` on greetd). Sandboxed apps reach it through oo7's Secret portal.

`BRASA_DEBUG_FRAMES=1` makes the compositor log every frame it draws, every frame that reaches the screen and which windows get frame callbacks (for "the app never appears" bugs).

`brasa-compositor --nested` runs it in a window on another desktop, for trying changes without the VM (untested so far). X11 apps run through xwayland-satellite when it is installed (the session installs it).

**Liquid glass:** panels whose layer-shell namespace starts with `kindling-` are Kindling glass (bar and pill Thin, dock Clear, others Regular). Behind them the compositor draws what is underneath lightly blurred and saturated, toned into the material's brightness range (dark glass dims it to at most 55%, light glass lifts it to at least 50%, the dock barely tones it), bent near the edges like the rim of a thick lens (with a slight colour split), and with light catching the edges that face up; all masked by the panel's own alpha, so only the glass itself changes. Every number comes from the glass tokens. The compositor sets `KINDLING_GLASS=liquid` for the programs it starts, and Kindling panels then use their light tint and a lighter shadow; elsewhere (Plasma, software GPUs, `BRASA_NO_BLUR=1`) they use the heavier solid tint, which keeps text readable without any of this.

**Window list and minimise:** the compositor offers wlr-foreign-toplevel-management, so docks see every window (title, app id, state) and can focus, minimise, restore or close them. Windows minimise from the title bar's minimise button, Super+M, or the app; the test dock shows running apps (pinned or not) with a dot and brings their windows back when clicked. `wlrctl toplevel list` (installed in the test VM) shows the same list.

Known gaps (next steps in the plan): no screen sharing, session lock, input-method or output-configuration protocols, no app menus in the bar, a single GPU, integer scale only (2x above about 180 dpi). In the VM it draws on this machine's GPU (see below); with `BRASA_VM_GPU=none` it draws in software, composes every frame in full, and Kindling apps fall back to iced's CPU renderer, which has no transparency (the dock's shelf shows as a dark box). `BRASA_FULL_REDRAW=1` makes it repaint every frame in full on a real GPU too, to rule out damage tracking when something looks stale. Not yet run on real hardware.

## Brasa Settings

`brasa-settings` (`ui/settings`) is Brasa's Settings app, replacing KDE's System Settings and the interim tools the bar opens: an iced window in Kindling's look (dark and light from `KINDLING_MODE`, every size mode from `KINDLING_SIZE`) with a sidebar of pages. Pages appear once they work, in everyday-first order (network, Bluetooth, sound; displays, appearance; screen lock, power; users, keyboard and mouse, default apps; updates, about). Page names are the plain ones other Linux desktops use. The bar's Brasa menu "Settings" item opens it, and the status menus' "Network settings", "Sound settings" and "Bluetooth settings" open it on that page; an open Settings window is brought forward instead of a second one. `brasa-settings network|bluetooth|sound|displays|appearance|screen-lock|power|users|keyboard|default-apps|about` opens a page directly; started while Settings is open, it hands the page to the open window (over `$XDG_RUNTIME_DIR/brasa-settings.sock`) and exits. The interim tools (`nm-connection-editor`, `pavucontrol`) are gone from the Brasa session.

- **Network:** each wired connection (cable in or not, speed, connect or disconnect) and Wi-Fi (on or off, the networks in range with signal and lock, connected and saved marks). Opening a network joins it, asking for the password right in the list; networks that need a username and password (WPA/WPA2 Enterprise, PEAP or TTLS with MSCHAPv2, with an optional domain to check the network's certificate against the system's authorities) and hidden networks ("Other network…", by name and security) join the same way. A network that connects is saved; one that fails isn't. For a connected network or cable: its IPv4 and IPv6 addresses, gateway, DNS servers and hardware address, and "IP settings…" to switch between automatic and manual (address, prefix, gateway) and set your own DNS servers; saved passwords are kept when it reconnects with them. Saved networks, in range or not, can be forgotten. WEP isn't offered. The page asks the Wi-Fi radio to look again whenever it opens.
- **Bluetooth** (in the sidebar only on computers with Bluetooth, like the bar's icon): on or off, the computer's Bluetooth name, paired devices with their kind and battery (connect, disconnect, forget), and nearby devices to pair, looked for while the page is open. The bar stays the pairing agent, so a code to check appears in its Bluetooth menu, which opens by itself.
- **Sound:** the output and input device (dropdowns), each with a volume slider, level and mute button, and every app playing sound with its own volume and mute. Sliders apply when let go.

- **Displays:** a picture of the screens to scale, in their places (click one to choose it; screens that are off are listed under it), and for the chosen screen: on or off, resolution (the screen's preferred one marked recommended), refresh rate and scale (100 to 200%); resolutions are listed widest first. Apply sends the change through the compositor (wlr-output-management, `ui/settings/src/outputs.rs`), then asks "Keep these display settings?" and goes back to the previous ones by itself after 15 seconds unless kept, in case a screen went black. Kept settings are written to `~/.config/brasa/settings.toml` as `[[display]]` entries under each screen's make, model and serial, so they come back after a restart or re-plug. Screens that look alike (same make and model, no serial numbers, like the VM's two) are saved under their connector names instead, since one shared entry would be given to both. Screens in use sit side by side, top-aligned, in their left-to-right order; changing a screen's size or turning one on or off lays them out again. The last screen in use can't be turned off.
- **Appearance:** dark or light (two miniature windows to pick from), the accent colour (Ember, Brasa's own, or Red, Pink, Purple, Blue, Teal, Green, Graphite), and the background: one of the six Brasa wallpapers (shown in the current mode's version) or a picture of your own, picked through the desktop's file chooser and copied to `~/.local/share/brasa/wallpapers`. Chosen items carry a check badge rather than an outline. Saved straight away to `[appearance]` in the settings file (`mode`, `accent`, `wallpaper`: an installed wallpaper's id or an image path); anything not chosen keeps the session's default (`brasa.compositor.theme`, ember, the Brasa wallpaper). Everything follows within a second without restarting: the compositor (title bars, shadows, wallpaper), the bar, dock and notifications, Settings itself, the lock screen (next time it shows), and apps through `brasa-portal`, which sends `SettingChanged` for the colour scheme and accent. The login screen keeps the session's theme (it has no user settings).
- **Power:** the battery (on computers with one), the power mode (Power saver, Balanced, Performance, through power-profiles-daemon), how long before the computer sleeps when no one uses it (`[idle] sleep_after`, the compositor suspends through systemd once per idle stretch; brasa-lockd locks first), and what the power button and a laptop's lid do (`[power]`: sleep, shut down, lock or nothing; the lid only on laptops, and nothing happens while another screen is on). The compositor takes logind's `handle-power-key` and `handle-lid-switch` inhibitor locks through a `systemd-inhibit` child that dies with it (`ui/compositor/src/power.rs`), so each person's choice applies without admin rights; defaults match what logind did (power button shuts down, lid sleeps).
- **Users:** the people who use the computer, through AccountsService (`services.accounts-daemon`): add accounts (name, user name made from it, standard or administrator, password), remove them (keeping or deleting their files), and change a name, picture (through the file chooser), account type or password. Changes beyond your own name, picture and password ask for an administrator's password through Brasa's admin prompt; the last administrator can't be removed or made standard. Passwords are hashed (SHA-512 crypt) before they are sent. Pictures appear on the login and lock screens too. New accounts are added outside the declared NixOS config (NixOS keeps them, as `users.mutableUsers` is on).
- **Keyboard & mouse:** keyboard layouts from xkeyboard-config's list (search by name or country, add, remove, reorder; Super+Space switches when there are several), key repeat delay and speed with a field to try them, mouse speed, acceleration and natural scrolling, and, on computers with a touchpad, its speed, tap to click and natural scrolling (`[input]`; the compositor applies them to libinput and the keymap straight away).
- **Default apps:** which installed app opens web links, mail, folders, text, pictures, music, videos and PDFs (written to `~/.config/mimeapps.list`, which apps and file managers read), and which terminal Super+Enter opens (`[apps] terminal`).
- **About:** the Brasa mark, edition and version, computer name, processor, memory, storage and kernel.
- **Updates** waits until there is a way for installed PCs to get updates (to be designed).
- **Screen lock:** how long before the session locks, before the screens turn off, and before they turn off once locked (`[idle]` in the settings file, "Never" included). Saved as soon as it changes; the compositor follows within half a second.

Kindling gained a dropdown (`components::dropdown`, in the gallery), the monitor, lock and palette icons, accent colour presets (`tokens::AccentColor`: each made from ember's tokens by keeping their brightness and changing the hue, all passing the same contrast tests in both modes; `Mode::palette()` returns the program's chosen accent, set with `set_accent`) and `kindling::appearance`, which reads `[appearance]` and follows changes to it (`Follow`), for every Kindling program.

Apps started from the bar and dock now run in their own systemd scope (`systemd-run --user --scope`), so they outlive the panel that started them: a panel exits when its screen goes away and systemd stops everything in the panel's service before restarting it, which used to take Settings (and any app opened from the dock) with it.

Known gaps: screens can't be dragged into place yet (only side by side), no rotation (the compositor refuses it), the Bluetooth page and WPA Enterprise couldn't be tried in the VM (no Bluetooth adapter, no enterprise network); Bluetooth PIN entry for old devices still isn't supported; apps that only read GTK's own settings (not the portal) and Qt apps don't follow the accent or mode yet (GTK/Qt theming is a later step).

## Installer test

```bash
./vm.sh install-test fresh   # build the test ISO, boot it under UEFI with a blank 64 GB disk
./vm.sh shots 10 30          # watch it install the plain desktop and restart into it
```

Status: erase-disk installs of the plain desktop work end to end in the VM, both plain and encrypted (partition, install over the network, restart, unlock at the boot prompt, log in). Install-alongside is implemented and unit-tested but not yet run in the VM; Wi-Fi can't be tested in the VM (it has no Wi-Fi card), so the Network step has only been checked by unit tests and its wired skip. `BRASA_ISO=installer-test-encrypted ./vm.sh install-test fresh` tests an encrypted install (passphrase `brasa-test-pass`, typed at boot). The test ISO (`installer-test`) installs by itself, but only onto a disk whose serial is `brasa-test-disk`, which only this VM has; on any other machine it does nothing on its own. `BRASA_ISO=installer ./vm.sh install-test` boots the normal ISO instead, to click through by VNC. The test disk lives in the Podman volume `brasa-vm-disks`. Outside the ISO (no `/etc/brasa-installer`), the installer runs in practice mode and never touches a disk.

## Working on look and flow in the VM

```bash
./vm.sh start      # build and boot the plain desktop in a VM (BRASA_VM_HOST=blaze for Blaze); connect a VNC viewer to localhost:5900 (no password, localhost only)
./vm.sh shots 16 1 # save 16 screenshots, 1 s apart, to .cache/shots/ (catches the boot animation)
./vm.sh shot       # one screenshot
tools/vnc-input.py click 24 14 sleep 1 type brasa key Return   # click and type in the VM (Brasa session)
./vm.sh log        # serial console output
./vm.sh restart    # rebuild and reboot after changing the config (this drops your VNC connection)
./vm.sh stop
```

Each `./vm.sh start` keeps only the VM it boots and garbage-collects the rest of the `brasa-nix` store, so old VM images (several GB each) don't pile up; build inputs are kept, so rebuilds stay fast. Don't run `nix-collect-garbage` by hand through `nix.sh`: it also deletes the container's own tools, which live in the same store. If the store ever breaks, `podman volume rm brasa-nix` and start again (everything in it can be rebuilt). The VM draws with this machine's GPU: `vm.sh` gives it a virtual GPU (virtio-gpu) that passes OpenGL (virgl) and Vulkan (Venus) through to the host card, preferring the AMD one (`BRASA_VM_GPU=/dev/dri/renderD…` picks another, `none` goes back to software rendering on a plain virtual VGA card). This is not PCI passthrough: the card stays with Ubuntu and nothing on the host is changed; it only needs the user to be able to open `/dev/dri/renderD*`. QEMU renders offscreen (`egl-headless`) and VNC shows the result; screenshots then come from VNC, since QEMU's own screen copy has no image with a GPU. In the VM, Kindling apps use wgpu's OpenGL path (`WGPU_BACKEND=gl`, set in `modules/vm-test.nix`): its Vulkan path over Venus smears changing text. The VM starts from a clean disk each time and still can't test HDR, VRR, real display output or true GPU performance. To log in to the VM, the user is `brasauser` and the test password is set in `modules/vm-test.nix`. It exists only in the VM; a real install has no default password. A viewer is not installed by default; on Ubuntu, `sudo apt install remmina` or `tigervnc-viewer`.

The boot animation is a Plymouth theme (`assets/plymouth/`, `pkgs/plymouth-brasa.nix`, `modules/plymouth.nix`): the coal hexagon with a pulsing core and "brasa" under it. Status: it shows in the VM (hexagon, pulsing core, "Brasa", a loading wheel at the bottom, no boot text). In the VM only, the virtual `bochs` GPU is put in the initrd and `amdgpu` is left out of it; without that Plymouth waits 8 s for a screen and falls back to its plain text theme. On the real PC `amdgpu` is in the initrd, which has not been tried yet. The SeaBIOS and early-kernel lines you may glimpse in the VM come from QEMU's direct kernel boot, not from Brasa.

## Boot menu

Blaze boots straight to the animation with no menu (`boot.loader.timeout = 0`). Menu entries are named Brasa, not NixOS (`system.nixos.distroName` in `modules/desktop/base.nix`). The menu, when opened, lists the 5 most recent system versions, and a weekly clean-up (`brasa-prune-versions` timer, catching up after the PC was off) deletes older versions and frees the disk space. Both use `brasa.keepVersions` (default 5) in `modules/desktop/boot.nix`. To open the systemd-boot menu (older generations for rollback, other OSes), **hold Space** while the PC powers on, until the menu appears. Tapping other keys such as Down arrow also works on most firmware. Some firmware only reads the keyboard after its logo; if the menu doesn't show, hold the key from the moment you press power, or restart and try again.

To always show the menu, set `boot.loader.timeout` to a number of seconds (for example `5`) in `hosts/blaze/default.nix`. This applies to Blaze with a keyboard; Spark will need a controller-based way to reach it.

## SSH (off by default)

Blaze has no SSH server. To turn it on, set `brasa.ssh.enable = true;` in `hosts/blaze/default.nix` and paste your public key into `keys.nix`. It is key-only, root login is off, and there is no default password.

## High refresh, VRR and HDR

The OS provides a recent kernel, Mesa and Plasma 6 on Wayland, which support all three on the RX 9070 XT. The choices themselves are per-monitor runtime settings: System Settings > Display & Monitor (mode, refresh rate, Adaptive Sync "Automatic", HDR), checked with `kscreen-doctor -o`. The Steam Gamescope session starts with `--hdr-enabled --adaptive-sync`. HDR in Proton games is per game (`PROTON_ENABLE_HDR=1`), and a mode needs a DisplayPort/HDMI link with enough bandwidth. None of this has been tested on the real monitor.

## Installing on the PC (manual, destructive)

Not scripted on purpose: partitioning writes to a real disk, so you do it yourself, from the NixOS installer USB, and you choose the target disk.

1. Boot the installer, partition and mount the target disk (EFI partition at `/mnt/boot`, root at `/mnt`).
2. Replace `hosts/blaze/hardware.nix` with `nixos-generate-config --show-hardware-config --root /mnt`.
3. `nixos-install --flake .#blaze`
4. Set the user's password: `nixos-enter --root /mnt -c 'passwd brasauser'`

## Safety rules

- Flashing or partitioning a disk is always a manual step; tooling here never writes to physical disks.
- Nothing outside this project directory is touched (the Podman image and the `brasa-nix` volume live in Podman's own storage).
- ROMs, recomps and Switch dumps never go in the repo (see `.gitignore`).

## License

Brasa's source code is MIT licensed (`LICENSE`). The Brasa name, edition names, logo and boot animation artwork are not covered and stay all rights reserved; see `assets/BRANDING.md`. Third-party pieces keep their own licenses (Phosphor icons MIT, Inter and Space Grotesk OFL, and every NixOS package its own). Distributing Brasa (for example an installer ISO) means making the source of its GPL components available and keeping license notices; using it yourself carries no obligations.
