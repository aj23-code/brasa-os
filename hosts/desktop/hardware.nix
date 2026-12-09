# PLACEHOLDER so the configuration evaluates. The plain desktop only runs as a
# test VM, which brings its own disks; these values are never used.
{ ... }:
{
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
  };
  fileSystems."/boot" = {
    device = "/dev/disk/by-label/BOOT";
    fsType = "vfat";
  };
  nixpkgs.hostPlatform = "x86_64-linux";
}
