# The plain Brasa desktop: no gaming, no developer tools, no specific hardware.
# This is what the desktop shell is designed and tested on (`./vm.sh start`).
# It is a test configuration, not a machine: there is nothing to install it on.
{ pkgs, ... }:
{
  imports = [
    ./hardware.nix
    ../../modules/vm-test.nix
  ];

  networking.hostName = "brasa-desktop";

  # Test tools. wlrctl drives the compositor's window list from a terminal
  # (wlrctl toplevel list, minimize, focus), to test what the dock does
  # without clicking; notify-send sends test notifications to the popups;
  # GTK's widget factories and libadwaita's demo show Brasa's GTK themes
  # (qt5ct and qt6ct, from the session, do the same for Qt).
  environment.systemPackages = [
    pkgs.wlrctl
    pkgs.libnotify
    # Tray icons to test the bar's tray with: nm-applet --indicator
    # registers through libayatana-appindicator (an object path), CopyQ
    # through Qt (a bus name); both export dbusmenu menus.
    pkgs.networkmanagerapplet
    pkgs.copyq
    # Watches what the machine contacts (the privacy check, docs/privacy.md).
    pkgs.tcpdump
    # Screen capture: grim takes screenshots through wlr-screencopy (from the
    # session); brasa-share-test serves a getDisplayMedia page on
    # http://localhost:8000 to try screen sharing in Firefox.
    (pkgs.writeShellScriptBin "brasa-share-test" ''
      exec ${pkgs.python3}/bin/python3 -m http.server 8000 --bind 127.0.0.1 --directory ${../../tools/screen-share-test}
    '')
    (pkgs.linkFarm "gtk-test-apps" [
      { name = "bin/gtk3-widget-factory"; path = "${pkgs.gtk3.dev}/bin/gtk3-widget-factory"; }
      { name = "bin/gtk4-widget-factory"; path = "${pkgs.gtk4.dev}/bin/gtk4-widget-factory"; }
      { name = "bin/adwaita-1-demo"; path = "${pkgs.libadwaita.devdoc}/bin/adwaita-1-demo"; }
    ])
  ];
}
