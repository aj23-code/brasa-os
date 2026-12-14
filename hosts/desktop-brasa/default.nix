# The plain Brasa desktop on Brasa's own compositor instead of Plasma: where the
# compositor and shell are tried out (`BRASA_VM_HOST=desktop-brasa ./vm.sh start`).
# A test configuration like hosts/desktop; it logs in straight to the session.
{ pkgs, ... }:
{
  imports = [
    ../desktop/hardware.nix
    ../../modules/vm-test.nix
  ];

  networking.hostName = "brasa-desktop";
  brasa.session = "brasa";

  # A browser to try the compositor with.
  programs.firefox.enable = true;
  # Drives the compositor's window list from a terminal (wlrctl toplevel list,
  # minimize, focus), to test what the dock does without clicking.
  # notify-send sends test notifications to the popups.
  # GTK's widget factories and libadwaita's demo show Brasa's GTK themes
  # (qt5ct and qt6ct, from the session, do the same for Qt); Dolphin shows
  # its KDE colours.
  environment.systemPackages = [
    pkgs.wlrctl
    pkgs.libnotify
    pkgs.kdePackages.dolphin
    (pkgs.linkFarm "gtk-test-apps" [
      { name = "bin/gtk3-widget-factory"; path = "${pkgs.gtk3.dev}/bin/gtk3-widget-factory"; }
      { name = "bin/gtk4-widget-factory"; path = "${pkgs.gtk4.dev}/bin/gtk4-widget-factory"; }
      { name = "bin/adwaita-1-demo"; path = "${pkgs.libadwaita.devdoc}/bin/adwaita-1-demo"; }
    ])
  ];
}
