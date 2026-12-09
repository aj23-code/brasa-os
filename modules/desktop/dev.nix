# Developer tools, for Forge (or any Brasa desktop that wants them).
# A minimal starting set; Forge's real toolchain is decided when Forge is built.
{ config, lib, pkgs, ... }:
{
  options.brasa.dev.enable = lib.mkEnableOption "developer tools (compilers, build tools)";

  config = lib.mkIf config.brasa.dev.enable {
    environment.systemPackages = with pkgs; [
      gcc
      gnumake
      pkg-config
      python3
    ];
  };
}
