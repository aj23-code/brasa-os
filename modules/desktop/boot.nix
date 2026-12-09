{ config, lib, pkgs, ... }:
let
  # How many system versions to keep: shown in the boot menu and kept on disk.
  keep = config.brasa.keepVersions;
in
{
  options.brasa.keepVersions = lib.mkOption {
    type = lib.types.ints.positive;
    default = 5;
    description = "System versions kept for rollback: listed in the boot menu and kept on disk by the weekly clean-up.";
  };

  config = {
    # Boot animation: just "Brasa" (the edition name shows once the OS is up).
    boot.plymouth = {
      enable = true;
      theme = "brasa";
      themePackages = [ (pkgs.callPackage ../../pkgs/plymouth-brasa.nix { }) ];
    };

    # No text during boot: kernel and systemd messages off, no blinking cursor.
    boot.consoleLogLevel = 0;
    boot.kernelParams = [
      "quiet"
      "splash"
      "udev.log_level=3"
      "rd.udev.log_level=3"
      "systemd.show_status=false"
      "rd.systemd.show_status=false"
      "vt.global_cursor_default=0"
    ];

    # Straight to the animation with no boot menu; hold Space at power-on to get it
    # (older versions for rollback, other operating systems). See README.
    boot.loader.timeout = 0;
    boot.loader.systemd-boot.enable = true;
    boot.loader.systemd-boot.configurationLimit = keep;
    boot.loader.efi.canTouchEfiVariables = true;

    # Weekly clean-up: delete system versions beyond the newest `keep`, then free
    # whatever nothing uses any more. Runs late if the PC was off at the time.
    systemd.services.brasa-prune-versions = {
      description = "Keep the ${toString keep} newest system versions and free disk space";
      serviceConfig.Type = "oneshot";
      script = ''
        ${config.nix.package}/bin/nix-env --profile /nix/var/nix/profiles/system --delete-generations +${toString keep}
        ${config.nix.package}/bin/nix-collect-garbage
      '';
    };
    systemd.timers.brasa-prune-versions = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = "weekly";
        Persistent = true;
        RandomizedDelaySec = "1h";
      };
    };
  };
}
