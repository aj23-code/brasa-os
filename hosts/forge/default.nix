# Forge: the Brasa desktop with developer tools on (modules/desktop/dev.nix).
# For CI and the VM (BRASA_VM_HOST=forge ./vm.sh start); installed PCs get
# Forge from the installer, which writes brasa.dev.enable into their config.
{ ... }:
{
  imports = [
    ../desktop/hardware.nix
    ../../modules/vm-test.nix
  ];

  networking.hostName = "brasa-forge";
  brasa.dev.enable = true;
}
