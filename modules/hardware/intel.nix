{ pkgs, ... }:
{
  # Intel Core processors, and Intel graphics when there are any: microcode
  # updates, and hardware video decoding on the integrated graphics. Mesa
  # already drives Intel graphics.
  hardware.cpu.intel.updateMicrocode = true;
  hardware.enableRedistributableFirmware = true;
  hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];
}
