{ ... }:
{
  # Interim desktop until Brasa has its own compositor and shell.
  # Kept in one module so it can be swapped out without touching the rest.
  services.desktopManager.plasma6.enable = true;
  services.displayManager.sddm = {
    enable = true;
    wayland.enable = true;
  };
}
