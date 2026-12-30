# xwayland-satellite (X11 apps such as Steam) with Brasa's patch: an X11 app's
# own minimize and maximize buttons reach the compositor. Upstream (0.8.3)
# passes on only fullscreen, so Steam's buttons did nothing. The patch turns
# WM_CHANGE_STATE (iconic) into xdg_toplevel minimize, and
# _NET_WM_STATE_MAXIMIZED_* into maximize, and writes the maximized state back
# to _NET_WM_STATE so the app's button shows maximize or restore.
{ xwayland-satellite }:
xwayland-satellite.overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [ ./xwayland-satellite-window-states.patch ];
})
