# Settings for the QEMU test VM only (`system.build.vm`, see vm.sh). Everything
# here sits under virtualisation.vmVariant, so a real install gets none of it:
# no test password, no autologin, no Kindling test panels.
{ config, lib, brasaPkgs, ... }:
{
  virtualisation.vmVariant = {
    virtualisation = {
      memorySize = 4096;
      cores = 4;
      # virtiofsd cannot run inside rootless Podman, so ship the store as a disk
      # image and share no host directories.
      useNixStoreImage = true;
      sharedDirectories = lib.mkForce { };
    };

    # The VM adds a serial console, which makes Plymouth fall back to text mode.
    boot.kernelParams = [ "plymouth.ignore-serial-consoles" ];
    # The VM's display is the virtual "bochs" GPU, which must be in the initrd or
    # Plymouth waits 8 s and gives up. Real GPU drivers are dropped there.
    # (qemu-vm's own modules are kept.)
    boot.initrd.kernelModules = lib.mkForce [
      "bochs"
      "dm_mod"
      "virtio_balloon"
      "virtio_console"
      "virtio_rng"
    ];

    # Test login so the desktop can be tried; real installs have no default password.
    users.users.${config.brasa.user}.initialPassword = "brasa";
    services.displayManager.autoLogin = {
      enable = true;
      user = config.brasa.user;
    };

    # Kindling test panels: the menu bar, the dock (above Plasma's own panel) and
    # the component gallery.
    environment.systemPackages = [ brasaPkgs.kindling-panel-test ];
    environment.etc = {
      "xdg/autostart/kindling-bar.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling test menu bar
        Exec=kindling-panel-test bar
        X-KDE-autostart-phase=2
      '';
      "xdg/autostart/kindling-dock.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling test dock
        Exec=env KINDLING_DOCK_MARGIN=68 kindling-panel-test dock
        X-KDE-autostart-phase=2
      '';
      "xdg/autostart/kindling-gallery.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling gallery
        Exec=kindling-gallery
        X-KDE-autostart-phase=2
      '';
    };
  };
}
