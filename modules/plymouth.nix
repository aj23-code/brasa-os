{ pkgs, ... }:
{
  # Boot animation: just "Brasa" (the edition name shows once the OS is up).
  boot.plymouth = {
    enable = true;
    theme = "brasa";
    themePackages = [ (pkgs.callPackage ../pkgs/plymouth-brasa.nix { }) ];
  };

  # No text during boot: kernel and systemd messages off, no blinking cursor.
  boot.consoleLogLevel = 0;
  boot.kernelParams = [
    "quiet"
    "splash"
    "udev.log_level=3"
    "rd.udev.log_level=3"
    "systemd.show_status=false"
    "rd.systemd.show_status=false"
    "vt.global_cursor_default=0"
  ];
}
