{ config, lib, pkgs, brasaPkgs, ... }:
# Interim desktop until Brasa has its own compositor and shell.
# Kept in one module so it can be swapped out without touching the rest; a
# machine with brasa.session = "brasa" gets brasa-session.nix instead.
lib.mkIf (config.brasa.session == "plasma") {
  services.desktopManager.plasma6.enable = true;
  services.displayManager.sddm = {
    enable = true;
    wayland.enable = true;
  };

  # Brasa's wallpapers, all listed in Plasma's wallpaper picker. The identity
  # pair (Hearth for dark, Daybreak for light) is set once on each user's first
  # login; changing it afterwards in Plasma sticks.
  environment.systemPackages = [ brasaPkgs.brasa-wallpapers ];
  environment.etc."xdg/autostart/brasa-wallpaper.desktop".text = ''
    [Desktop Entry]
    Type=Application
    Name=Brasa wallpaper (first login)
    Exec=${pkgs.writeShellScript "brasa-wallpaper-once" ''
      marker="''${XDG_STATE_HOME:-$HOME/.local/state}/brasa/wallpaper-set"
      [ -e "$marker" ] && exit 0
      sleep 3
      plasma-apply-wallpaperimage /run/current-system/sw/share/wallpapers/Brasa && {
        mkdir -p "$(dirname "$marker")"
        touch "$marker"
      }
    ''}
    X-KDE-autostart-phase=2
  '';
}
