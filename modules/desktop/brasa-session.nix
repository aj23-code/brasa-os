# The Brasa session: Brasa's own compositor (ui/compositor) instead of Plasma.
#   brasa.session = "brasa"      use it (default "plasma", the interim desktop)
#   brasa.compositor.startup     shell programs started with it (bar, dock, ...)
# Being built: login is greetd with a text greeter until the Kindling greeter
# exists, and there is no lock screen, settings app or portal setup yet (see
# docs/replacing-plasma.md). Only the test VM uses it so far.
{ config, lib, pkgs, brasaPkgs, ... }:
let
  cfg = config.brasa;
  greeter = pkgs.tuigreet or pkgs.greetd.tuigreet;
  startArgs = lib.concatMapStringsSep " " (cmd: "--spawn ${lib.escapeShellArg cmd}") cfg.compositor.startup;
  session = pkgs.writeShellScriptBin "brasa-session" ''
    export XDG_SESSION_TYPE=wayland
    export XDG_CURRENT_DESKTOP=Brasa
    export XDG_SESSION_DESKTOP=brasa
    export XCURSOR_THEME=''${XCURSOR_THEME:-Adwaita}
    export XCURSOR_SIZE=''${XCURSOR_SIZE:-24}
    export XCURSOR_PATH=''${XCURSOR_PATH:-$HOME/.icons:/run/current-system/sw/share/icons}
    export KINDLING_MODE=''${KINDLING_MODE:-${cfg.compositor.theme}}
    export BRASA_WALLPAPER=''${BRASA_WALLPAPER:-/run/current-system/sw/share/wallpapers/Brasa}
    # No GPU render node (a VM without a GPU, a broken driver): Kindling apps draw
    # on the CPU. wgpu on Mesa's software Vulkan draws them half-finished under
    # load; iced's CPU renderer is reliable but has no transparency.
    if ! ls /dev/dri/renderD* >/dev/null 2>&1; then
      export ICED_BACKEND=''${ICED_BACKEND:-tiny-skia}
    fi
    # Wayland for apps that still default to X11.
    export MOZ_ENABLE_WAYLAND=1 NIXOS_OZONE_WL=1 QT_QPA_PLATFORM="wayland;xcb" SDL_VIDEODRIVER="wayland,x11"
    # Logs go to the journal (journalctl -t brasa-compositor).
    exec ${pkgs.systemd}/bin/systemd-cat -t brasa-compositor brasa-compositor --tty --desktop ${startArgs}
  '';
in
{
  options.brasa = {
    session = lib.mkOption {
      type = lib.types.enum [ "plasma" "brasa" ];
      default = "plasma";
      description = "Which desktop session to run: the interim KDE Plasma, or Brasa's own compositor.";
    };
    compositor.startup = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "kindling-panel-test bar" ];
      description = "Commands the Brasa session starts once the compositor is up.";
    };
    compositor.theme = lib.mkOption {
      type = lib.types.enum [ "dark" "light" ];
      default = "dark";
      description = "Kindling theme for the compositor and shell until there is a settings app.";
    };
  };

  config = lib.mkIf (cfg.session == "brasa") {
    environment.systemPackages = [
      brasaPkgs.brasa-ui
      brasaPkgs.brasa-wallpapers
      session
      pkgs.xwayland-satellite # X11 apps (Steam, older programs)
      pkgs.foot # terminal (Super+Enter) until the core apps are chosen
      pkgs.adwaita-icon-theme # pointer and app icons until Brasa has its own
      pkgs.hicolor-icon-theme
      # Interim settings the status menus open, until Brasa's Settings app.
      pkgs.networkmanagerapplet # nm-connection-editor
      pkgs.pavucontrol
    ];
    fonts.packages = [ pkgs.inter ];
    # Plasma linked these for its picker; the compositor reads them from here.
    environment.pathsToLink = [ "/share/wallpapers" "/share/icons" ];

    # Login: a text greeter on tty1 for now (the Kindling greeter comes later).
    services.greetd = {
      enable = true;
      settings.default_session = {
        command = "${lib.getExe greeter} --time --remember --asterisks --cmd brasa-session";
        user = "greeter";
      };
    };

    # What the bar's status menus read: battery and power modes, Bluetooth.
    # (NetworkManager and PipeWire come from base.nix.)
    services.upower.enable = true;
    services.power-profiles-daemon.enable = lib.mkDefault true;
    hardware.bluetooth.enable = lib.mkDefault true;

    security.polkit.enable = true;
    services.dbus.enable = true;
    # Apps that ask the desktop for files or screen sharing.
    xdg.portal = {
      enable = true;
      extraPortals = [ pkgs.xdg-desktop-portal-gtk ];
      config.common.default = [ "gtk" ];
    };
  };
}
