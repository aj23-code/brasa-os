# The COSMIC Store (Brasa's Store) with Brasa's patch: apps listed in
# /etc/brasa-store/hidden-apps (brasa.store.hiddenApps) aren't offered, so an
# app that is part of the system (Steam on Blaze) doesn't show "Install".
# Flatpak's remote filters don't help: they leave Flathub's app list whole,
# and the Store reads that list (and refreshes it itself) directly.
{ cosmic-store }:
cosmic-store.overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [ ./cosmic-store-hidden-apps.patch ];
})
