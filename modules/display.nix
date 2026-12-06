{ ... }:
{
  # High refresh, VRR and HDR need a recent kernel, Mesa and compositor, which
  # nixos-unstable plus modules/amd.nix provide. The per-monitor choices (mode,
  # refresh rate, Adaptive Sync, HDR) are runtime settings, not NixOS options:
  #   Plasma:   System Settings > Display & Monitor (per output; HDR toggle, VRR "Automatic")
  #   Check:    kscreen-doctor -o
  # HDR also needs a DisplayPort/HDMI link with enough bandwidth for the mode.

  # Steam's Gamescope session (pick it at the login screen) with HDR and VRR on.
  programs.steam.gamescopeSession.args = [
    "--hdr-enabled"
    "--adaptive-sync"
  ];
}
