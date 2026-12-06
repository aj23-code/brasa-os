{ config, lib, ... }:
{
  imports = [
    ./hardware.nix
    ../../modules/amd.nix
    ../../modules/gaming.nix
    ../../modules/display.nix
    ../../modules/plymouth.nix
    ../../modules/desktop-plasma.nix
  ];

  networking.hostName = "brasa-blaze";

  # Only used by `system.build.vm` (the VM boot test), not by a real install.
  virtualisation.vmVariant.virtualisation = {
    memorySize = 4096;
    cores = 4;
    # virtiofsd cannot run inside rootless Podman, so ship the store as a disk
    # image and share no host directories.
    useNixStoreImage = true;
    sharedDirectories = lib.mkForce { };
  };
  # The VM adds a serial console, which makes Plymouth fall back to text mode.
  virtualisation.vmVariant.boot.kernelParams = [ "plymouth.ignore-serial-consoles" ];
  # In the VM the display is the virtual "bochs" GPU, which must be in the initrd or
  # Plymouth waits 8 s and gives up. amdgpu is dropped there: with no AMD GPU it only
  # delays the initrd by about 6 s. (qemu-vm's own modules are kept.)
  virtualisation.vmVariant.boot.initrd.kernelModules = lib.mkForce [
    "bochs"
    "dm_mod"
    "virtio_balloon"
    "virtio_console"
    "virtio_rng"
  ];

  # Test login for the VM only, so the desktop can be tried. The real install has no
  # default password: you set one at install time (see README).
  virtualisation.vmVariant.users.users.${config.brasa.user}.initialPassword = "brasa";

  # Skip the boot menu text; hold a key (e.g. space) at power-on to get it back.
  boot.loader.timeout = 0;
  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;
}
