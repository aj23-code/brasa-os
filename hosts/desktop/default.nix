# The plain Brasa desktop: no gaming, no developer tools, no specific hardware.
# This is what the desktop shell is designed and tested on (`./vm.sh start`).
# It is a test configuration, not a machine: there is nothing to install it on.
{ ... }:
{
  imports = [
    ./hardware.nix
    ../../modules/vm-test.nix
  ];

  networking.hostName = "brasa-desktop";
}
