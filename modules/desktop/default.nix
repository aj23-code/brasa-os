# The Brasa desktop OS. Blaze and Forge are both this system: the same desktop,
# shell and Kindling, with a few switches and their own hardware drivers.
#   brasa.gaming.enable  Steam, Gamescope, GameMode, MangoHud (Blaze turns it on)
#   brasa.gaming.gameMode.enable  game mode on the login screen (off; meant for Spark)
#   brasa.dev.enable     developer tools (Forge will turn it on)
#   brasa.ssh.enable     key-only SSH (off by default)
# Hardware lives in modules/hardware/, picked per machine in hosts/<name>/.
{ ... }:
{
  imports = [
    ../binary-cache.nix
    ./base.nix
    ./boot.nix
    ./brasa-session.nix
    ./ssh.nix
    ./gaming.nix
    ./dev.nix
    ./updates.nix
  ];
}
