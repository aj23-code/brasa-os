# Handoff: picking up on the Blaze PC

A note from the Claude session that worked on Brasa in the VM, for the session
that runs on the real Blaze PC. Delete this file once it's done with.

## Where things stand (2026-12-29)

Pushed in this round, from the user's first look at Brasa on real hardware:

- **Tray** for background apps in the bar (StatusNotifierItem): up to 4 icons
  shown, the rest behind a down-arrow drawer, right-click for the app's menu
  plus "Move to tray drawer" / "Show in bar". Tried in the VM with nm-applet
  and CopyQ.
- **File dialogs** (xdg-desktop-portal-gtk) follow the look: the portal now
  writes GNOME's dconf keys (gtk-theme, color-scheme, icons, pointer, font).
  Checked in the VM.
- **Firefox** shows minimize and maximize (dconf `button-layout` default).
  Checked in the VM.
- **Dock:** dragging no longer flickers; a click anywhere closes an item's
  menu; right-click then drag no longer lifts the dock up the screen. Checked
  in the VM, except that a press that closes a menu now only closes it (built,
  not yet tried).
- **Dock bounce** while an app starts (up to 45 s). Built and unit-tested, not
  yet seen in the VM (Files and the Store open too fast to show it).
- **Settings > Displays:** Move left/right (checked in the VM), and dragging
  screens beside, above or below each other with edge snapping (unit-tested;
  the first VM try lost the drop when released outside the picture, fixed but
  not yet re-tried).

## Progress on Blaze (2026-12-29, evening)

- Dynamic link error: gone. Blaze runs release 2026.12.30 with nix-ld, and the
  Claude desktop app works.
- Steam's slow start (1) and windowed Big Picture (2): the user no longer sees
  them since signing in to Steam.
- Fixed in the repo, not yet released or tried on Blaze (see CHANGELOG): Steam's
  minimise and maximise buttons (3; patched xwayland-satellite), Steam's pointer
  (4; the compositor passes XCURSOR_* and the session's app settings to
  systemd), the Store's "Install" for Steam (5; patched cosmic-store). To try
  them before a release, with the user running sudo:
  `sudo nixos-rebuild test --flake /etc/brasa#local --override-input brasa path:<this repo>`,
  then log out and back in (the compositor and xwayland-satellite only change
  with a new session). `test` lasts until the next restart.
- Tried on Blaze (`nixos-rebuild test`): better, per the user. Steam's close
  button and Big Picture work.
- Left for later (the user: "not terrible"): a window brought back from the
  tray (Steam's Library, Claude) shows black for about a second. Chromium-based
  apps throw away a hidden window's picture and repaint it when shown. Possible
  fix in the compositor: for a window shown again, wait for its second frame
  (at most about half a second). New windows open cleanly (checked with Files).
- Still open: the general "clunky" feel (6).
- Committed and pushed to main as a release, at the user's request
  (2026-12-29, late): 8b1a7a9 (Steam fixes), d286444 (dock hiding, main
  display, minimise fixes) and the dock previews and snapping below. All tried
  on Blaze.
- Tried on Blaze and working (2026-12-29, late): dock
  click toggle, dot/line, the fuller icon menu, live window previews (new
  protocol, ui/protocols; whole window shrunk into each card), snapping
  windows to screen edges (including the edge between the two screens). See
  CHANGELOG.
- Ideas not done: hovering a preview card could highlight that window on
  screen; the tray black flash above; the "clunky" feel.

## First job on Blaze: the dynamic link error

The user hit a dynamic link error getting Claude Code going on Blaze. Likely
cause: Claude Code's native binary is built for ordinary Linux and needs a
loader at /lib64, which NixOS lacks. Commit 69eab43 turns on `programs.nix-ld`
for every Brasa install (modules/desktop/base.nix), so updating to a release
with it (Settings > Updates, or `sudo nixos-rebuild switch --flake
/etc/brasa#local` after the flake lock points at it) should fix it. Confirm
the error is gone; if not, read the exact message: a missing library goes in
`programs.nix-ld.libraries` (see docs/using.md).

## Then: the Steam list (paused until we're on Blaze)

All need real hardware or the Blaze VM (`BRASA_VM_HOST=blaze ./vm.sh start`).

1. Steam slow to start (1-2 minutes every time) and a slow overlay. Run
   `steam` from a terminal and read what it prints while it loads.
2. Big Picture stays in a window instead of full screen. The compositor's
   Wayland fullscreen handling looks right (ui/compositor/src/state.rs
   `fullscreen_request`, shell.rs `set_fullscreen`); suspect the XWayland path
   (xwayland-satellite).
3. Steam's own minimize, maximize and close buttons do nothing. Likely
   xwayland-satellite not passing those requests through.
4. Steam doesn't use Brasa's pointer (Bibata). Check XCURSOR_* inside Steam's
   FHS environment and X resources (Xcursor.theme).
5. The Store shows Steam as "Install" though it's preinstalled as a system
   app: needs a cosmic-store change or hiding that entry.
6. The general "clunky" feel: frame timing, blur cost at high resolution and
   refresh, logs from the compositor.

Decided: Steam stays a system app for now (controller rules, game mode). Once
Brasa's own launcher replaces Gamescope it becomes optional (docs/direction.md).
Later idea, not started: linked gaming accounts with Brasa's own overlay in
place of Steam's and Discord's.

## How to work here

- Brasa's config on an installed PC is in /etc/brasa, not /etc/nixos
  (docs/using.md). The repo is the source; the PC follows releases.
- Never type the user's password; they run sudo themselves.
- Keep README and CHANGELOG updated with every change; narrow changes only.
- Commit only when asked, as marz with the GitHub noreply email (the global
  git config), ending with the Co-Authored-By line.
- Careful: you're running inside the desktop you're debugging. A compositor
  restart closes your terminal; a text console (Ctrl+Alt+F3) is safer for that.
