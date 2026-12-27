{ pkgs, ... }:
{
  # AMD Ryzen and Radeon. The newest Radeon cards need a recent kernel, Mesa
  # and firmware, so the latest kernel is used.
  boot.kernelPackages = pkgs.linuxPackages_latest;
  boot.initrd.kernelModules = [ "amdgpu" ];
  hardware.cpu.amd.updateMicrocode = true;
  hardware.enableRedistributableFirmware = true;
}
