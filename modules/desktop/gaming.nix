# Gaming, for Blaze (or any Brasa desktop that wants it).
{ config, lib, pkgs, ... }:
{
  options.brasa.gaming.enable = lib.mkEnableOption "Steam, Gamescope, GameMode and MangoHud";

  config = lib.mkIf config.brasa.gaming.enable {
    # 32-bit graphics drivers for Steam and older games.
    hardware.graphics.enable32Bit = true;

    programs.steam = {
      enable = true;
      remotePlay.openFirewall = true;
      gamescopeSession.enable = true;
      # High refresh, VRR and HDR in the Steam Gamescope session. HDR in Proton
      # games is per game (PROTON_ENABLE_HDR=1); desktop modes are set per monitor.
      gamescopeSession.args = [
        "--hdr-enabled"
        "--adaptive-sync"
      ];
    };
    programs.gamescope = {
      enable = true;
      capSysNice = true;
    };
    programs.gamemode.enable = true;

    # Steam is the only unfree package allowed.
    nixpkgs.config.allowUnfreePredicate = pkg:
      builtins.elem (lib.getName pkg) [
        "steam"
        "steam-original"
        "steam-unwrapped"
        "steam-run"
      ];

    environment.systemPackages = with pkgs; [ mangohud vulkan-tools ];
  };
}
