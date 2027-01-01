# xwayland-satellite (X11 apps such as Steam) with Brasa's patch: an X11 app's
# own minimize and maximize buttons reach the compositor. Upstream (0.8.3)
# passes on only fullscreen, so Steam's buttons did nothing. The patch turns
# WM_CHANGE_STATE (iconic) into xdg_toplevel minimize, and
# _NET_WM_STATE_MAXIMIZED_* into maximize, and writes the maximized state back
# to _NET_WM_STATE so the app's button shows maximize or restore.
# A second patch makes the X11 primary monitor always Brasa's main display
# ($XDG_RUNTIME_DIR/brasa/main-display). Upstream makes it the screen of the
# last focused X11 window, and Wine/Proton put full-screen games on the
# primary monitor: a game could open on the other screen, at its size, and
# its pointer came out offset from where Brasa showed it. The same patch keeps
# each toplevel at its screen's corner in X: upstream moved it only when its
# screen changed, so a game that placed its window at 0,0 before showing it
# stayed there, and Wine thought it was on the other screen. It also makes an
# X11 app's notification popup (Steam's toasts, or a window typed
# _NET_WM_WINDOW_TYPE_NOTIFICATION) a window of its own, with the app id
# "brasa-x11-notification", instead of a popup of the app's last focused
# window, where it was hidden whenever that window was minimised or in the
# tray; Brasa shows it in the main display's corner.
{ xwayland-satellite }:
xwayland-satellite.overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [
    ./xwayland-satellite-window-states.patch
    ./xwayland-satellite-games.patch
  ];
})
