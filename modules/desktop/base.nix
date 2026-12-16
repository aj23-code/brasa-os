{ config, lib, pkgs, ... }:
{
  options.brasa.user = lib.mkOption {
    type = lib.types.str;
    default = "brasauser";
    description = "Primary non-root account.";
  };

  config = {
    nix.settings.experimental-features = [ "nix-command" "flakes" ];

    # No NixOS manual among the apps (nixos-help, its app entry): Brasa is
    # the system people see. Man pages stay.
    documentation.nixos.enable = false;

    # The release this machine was first installed with. Do not bump it casually.
    system.stateVersion = "26.05";

    time.timeZone = lib.mkDefault "UTC";
    i18n.defaultLocale = lib.mkDefault "en_US.UTF-8";

    # Brasa, not NixOS, in the boot menu, os-release and the login screen. The
    # distribution ID stays "nixos" so NixOS tools keep working.
    system.nixos.distroName = "Brasa";
    networking.networkmanager.enable = true;
    hardware.graphics.enable = true;

    # No default password: the account stays locked until you set one at install
    # (see README). SSH is off unless brasa.ssh.enable is set (modules/ssh.nix).
    users.users.${config.brasa.user} = {
      isNormalUser = true;
      extraGroups = [ "wheel" "video" "audio" "input" "networkmanager" ];
    };

    # Finds printers and other machines' <name>.local on the network. This
    # computer announces its own name only when SSH is on, so it can be
    # reached as <hostname>.local; otherwise it stays quiet (docs/privacy.md).
    services.avahi = {
      enable = true;
      nssmdns4 = true;
      # Avahi announces by default unless told not to.
      settings.publish = {
        "disable-publishing" = !config.brasa.ssh.enable;
        "publish-addresses" = config.brasa.ssh.enable;
      };
    };

    services.pipewire = {
      enable = true;
      alsa.enable = true;
      alsa.support32Bit = true;
      pulse.enable = true;
    };
    security.rtkit.enable = true;

    environment.systemPackages = with pkgs; [ git rsync htop pciutils usbutils ];
  };
}
