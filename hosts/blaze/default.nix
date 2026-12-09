# Blaze: the gaming PC (Ryzen 5 7600X, RX 9070 XT). The Brasa desktop with
# gaming on and AMD drivers.
{ ... }:
{
  imports = [
    ./hardware.nix
    ../../modules/hardware/amd.nix
    ../../modules/vm-test.nix
  ];

  networking.hostName = "brasa-blaze";
  brasa.gaming.enable = true;
}
