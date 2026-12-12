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
  environment.systemPackages = [ pkgs.wlrctl pkgs.libnotify ];
}
