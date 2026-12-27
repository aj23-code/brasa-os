# Blaze: the gaming PC (AMD Ryzen and Radeon). The Brasa desktop with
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
