# Gaming, for Blaze (or any Brasa desktop that wants it): Steam, Gamescope,
# GameMode and MangoHud. Games run directly in Brasa's compositor (VRR for
# full-screen windows): Blaze is a desktop, made for gaming and for every day.
#
# Game mode (brasa.gaming.gameMode.enable, off; meant for Spark): a second
# session on the login screen where Gamescope owns the screen and runs a
# launcher full screen, like SteamOS. The launcher is meant to be Brasa's own
# (docs/replacing-plasma.md); until it exists it is Steam's console-style
# interface.
{ config, lib, pkgs, ... }:
let
  cfg = config.brasa.gaming;
  # Remember the session to come back to (brasa_login::sessions), for
  # whoever runs this.
  rememberSession = name: ''
    printf '%s' ${lib.escapeShellArg name} > /var/lib/brasa-sessions/"$(id -un)" 2>/dev/null || true
  '';
  gameMode = pkgs.writeShellScriptBin "brasa-game-mode" ''
    export XDG_SESSION_TYPE=wayland
    export XDG_CURRENT_DESKTOP=gamescope XDG_SESSION_DESKTOP=gamescope
    # Logs go to the journal (journalctl -t brasa-game-mode).
    exec ${pkgs.systemd}/bin/systemd-cat -t brasa-game-mode \
      gamescope --steam ${lib.escapeShellArgs cfg.gameMode.gamescopeArgs} -- ${cfg.gameMode.launcher}
  '';
  # Steam started with -steamos3 calls these SteamOS tools by name.
  # "Switch to Desktop" (power menu): remember the desktop and close Steam,
  # which ends game mode and brings back the login screen with Desktop picked.
  sessionSelect = pkgs.writeShellScriptBin "steamos-session-select" ''
    ${rememberSession "Desktop"}
    exec steam -shutdown
  '';
  # Steam's system-update check: 7 means "no update" (Brasa updates itself).
  steamosUpdate = pkgs.writeShellScriptBin "steamos-update" "exit 7";
  # From the desktop: remember game mode and log out, so the login screen
  # comes back with Game mode picked.
  toGameMode = pkgs.writeShellScriptBin "brasa-to-game-mode" ''
    ${rememberSession "Game mode"}
    session=$(loginctl show-user "$(id -un)" -p Display --value)
    exec loginctl terminate-session "$session"
  '';
  toGameModeEntry = pkgs.writeTextDir "share/applications/brasa-game-mode.desktop" ''
    [Desktop Entry]
    Type=Application
    Name=Game mode
    Comment=Log out and come back to a full-screen game launcher
    Exec=brasa-to-game-mode
    Icon=brasa-game-mode
    Categories=Game;
    OnlyShowIn=Brasa;
  '';
in
{
  options.brasa.gaming = {
    enable = lib.mkEnableOption "Steam, Gamescope, GameMode and MangoHud";
    gameMode.enable = lib.mkEnableOption "game mode: a login-screen session running a launcher full screen in Gamescope (for Spark; Blaze is a desktop)";
    gameMode.launcher = lib.mkOption {
      type = lib.types.str;
      # -gamepadui: the console-style interface. -steamos3: SteamOS's power
      # menu, with "Switch to Desktop" (steamos-session-select, above).
      default = "steam -gamepadui -steamos3 -pipewire-dmabuf";
      description = "What game mode runs full screen in Gamescope: Steam for now, Brasa's own launcher once it exists.";
    };
    gameMode.gamescopeArgs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      # HDR and VRR. HDR in Proton games is per game (PROTON_ENABLE_HDR=1).
      default = [ "--hdr-enabled" "--adaptive-sync" ];
      description = "Gamescope's options in game mode.";
    };
  };

  config = lib.mkIf cfg.enable (lib.mkMerge [ {

    # 32-bit graphics drivers for Steam and older games.
    hardware.graphics.enable32Bit = true;

    programs.steam = {
      enable = true;
      remotePlay.openFirewall = true;
      # GE-Proton, the community Proton with extra fixes (notably video
      # codecs, for cutscenes stock Proton can't play): in each game's
      # Compatibility menu beside Steam's own, updated with the system.
      extraCompatPackages = [ pkgs.proton-ge-bin ];
      # Protontricks: installs Windows components (runtimes, fonts) into a
      # game's Proton prefix when a game or mod needs one.
      protontricks.enable = true;
      # Not NixOS's Steam session (programs.steam.gamescopeSession): game
      # mode (above) is Brasa's.
    };
    # Steam is part of the system here: the Store doesn't offer Flathub's
    # copy too (it showed "Install" beside the Steam already installed).
    brasa.store.hiddenApps = [ "com.valvesoftware.Steam" ];
    programs.gamescope = {
      enable = true;
      capSysNice = true;
    };
    programs.gamemode.enable = true;

    # ntsync: the kernel's Windows-style synchronisation, which Wine and
    # Proton 10+ use for faster, smoother Windows games. Open to everyone,
    # as on other gaming systems.
    boot.kernelModules = [ "ntsync" ];
    services.udev.extraRules = ''
      KERNEL=="ntsync", MODE="0666"
    '';

    # Xbox wireless adapter (and Xbox controllers over USB): xone.
    hardware.xone.enable = true;

    # Graphics card control: LACT (fan curves, power limit, clocks and
    # undervolting), with AMD's overdrive switched on so the limits can move.
    services.lact.enable = true;
    hardware.amdgpu.overdrive.enable = true;

    # Unfree: Steam, and the Xbox wireless adapter's firmware (Microsoft's;
    # xone can't drive the adapter without it).
    brasa.unfreePackages = [
      "xone-dongle-firmware"
      "steam"
      "steam-original"
      "steam-unwrapped"
      "steam-run"
    ];

    environment.systemPackages = with pkgs; [
      mangohud
      vulkan-tools
      # LACT under a plain name, with Brasa's icon (credited in CREDITS.md).
      # Steam keeps its own name and icon: it's proprietary, so it's left as
      # Valve made it.
      (callPackage ../../pkgs/brasa-app-entries.nix { } {
        id = "gaming";
        entries = [
          { src = "${lact}/share/applications/io.github.ilya_zlobintsev.LACT.desktop"; name = "GPU Control"; icon = "brasa-gpu"; }
        ];
      })
    ];
  }
  (lib.mkIf cfg.gameMode.enable {
    brasa.loginSessions = [ { name = "Game mode"; command = "brasa-game-mode"; } ];
    environment.systemPackages = [ gameMode sessionSelect steamosUpdate toGameMode toGameModeEntry ];
  }) ]);
}
