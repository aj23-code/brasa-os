{ config, lib, ... }:
{
  options.brasa.ssh.enable = lib.mkEnableOption "key-only SSH access (keys come from keys.nix)";

  config = lib.mkIf config.brasa.ssh.enable {
    users.users.${config.brasa.user}.openssh.authorizedKeys.keys = import ../../keys.nix;

    services.openssh = {
      enable = true;
      settings = {
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
        PermitRootLogin = "no";
      };
    };
  };
}
