{ pkgs, ... }:
{
  # RDNA 4 (RX 9070 XT) needs a recent kernel, Mesa and firmware.
  boot.kernelPackages = pkgs.linuxPackages_latest;
  boot.initrd.kernelModules = [ "amdgpu" ];
  hardware.cpu.amd.updateMicrocode = true;
  hardware.enableRedistributableFirmware = true;
}
