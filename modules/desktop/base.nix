{ config, lib, pkgs, ... }:
{
  options.brasa.user = lib.mkOption {
    type = lib.types.str;
    default = "brasauser";
    description = "Primary non-root account.";
  };

  options.brasa.unfreePackages = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = ''
      The only unfree packages allowed, by name. Each module adds what it
      needs (Steam in gaming.nix, NVIDIA's driver in hardware/nvidia.nix).
    '';
  };

  options.brasa.responsiveGpu = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      On desktops (no battery), hold AMD graphics cards at their high power
      level. With the default, the card clocks up too slowly for the short
      bursts of desktop drawing, and moving windows misses a refresh on a few
      percent of frames. Newer cards still power down between frames, so it
      costs little at idle (about 2 W on an RX 9070 XT); on older cards it
      can cost more. Laptops are left alone.
    '';
  };

  config = {
    nixpkgs.config.allowUnfreePredicate = pkg: builtins.elem (lib.getName pkg) config.brasa.unfreePackages;

    nix.settings.experimental-features = [ "nix-command" "flakes" ];

    # No NixOS manual among the apps (nixos-help, its app entry): Brasa is
    # the system people see. Man pages stay.
    documentation.nixos.enable = false;

    # The release this machine was first installed with. Do not bump it casually.
    system.stateVersion = "26.05";

    # The time zone is /etc/localtime, set by the installer and changed in
    # Settings (Date & time) through timedated: NixOS would lock it if set
    # here. Without one, the clock shows UTC.
    time.timeZone = null;

    # Flatpak apps (Discord, ...) take the time zone from /etc/localtime only
    # if it points into /usr/share/zoneinfo, else from /etc/timezone, else UTC.
    # NixOS's link goes through /etc/zoneinfo and, with time.timeZone null,
    # writes no /etc/timezone, so they showed UTC. Keep /etc/timezone in step
    # with /etc/localtime, at boot and whenever Settings changes it.
    systemd.services.brasa-timezone-file = {
      description = "Write /etc/timezone from /etc/localtime, for Flatpak apps";
      wantedBy = [ "multi-user.target" ];
      serviceConfig.Type = "oneshot";
      script = ''
        zone=$(readlink /etc/localtime | sed -n 's#.*/zoneinfo/##p')
        if [ -n "$zone" ]; then
          echo "$zone" > /etc/timezone.new && mv /etc/timezone.new /etc/timezone
        else
          rm -f /etc/timezone
        fi
      '';
    };
    systemd.paths.brasa-timezone-file = {
      wantedBy = [ "multi-user.target" ];
      # The link itself is replaced, so watch it without following it.
      pathConfig.PathChanged = "/etc/localtime";
    };

    # Smooth desktop on AMD graphics (brasa.responsiveGpu): see the option.
    # Again after waking from sleep, which may reset it.
    systemd.services.brasa-responsive-gpu = lib.mkIf config.brasa.responsiveGpu {
      description = "Hold AMD graphics cards at their high power level on desktops";
      wantedBy = [ "multi-user.target" "post-resume.target" ];
      after = [ "systemd-udev-settle.service" "post-resume.target" ];
      serviceConfig.Type = "oneshot";
      script = ''
        # A laptop: leave power management alone. (Batteries of a wireless
        # mouse or keyboard have scope "Device" and don't count.)
        for b in /sys/class/power_supply/*; do
          [ "$(cat "$b/type" 2>/dev/null)" = Battery ] || continue
          [ "$(cat "$b/scope" 2>/dev/null)" = Device ] && continue
          echo "has a battery: leaving GPU power management alone"
          exit 0
        done
        for dev in /sys/class/drm/card*/device; do
          [ "$(basename "$(readlink -f "$dev/driver")")" = amdgpu ] || continue
          level="$dev/power_dpm_force_performance_level"
          [ -w "$level" ] || continue
          # Only cards driving a screen (the one the desktop draws with), not
          # an unused built-in GPU.
          card=$(basename "$(dirname "$dev")")
          grep -qx connected /sys/class/drm/"$card"-*/status 2>/dev/null || continue
          # Only from the default: a level set by hand or by a tool like LACT stays.
          [ "$(cat "$level")" = auto ] || continue
          echo high > "$level" && echo "$dev: high"
        done
      '';
    };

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

    # Swap in compressed memory: big games and shader compiling can outgrow
    # the RAM; zram squeezes the least-used pages instead of failing.
    zramSwap.enable = true;

    # Printing: printers on the network (and most USB ones) work without
    # drivers (IPP Everywhere, found through Avahi); apps' print dialogs list them.
    # Settings > Printers adds, removes and manages them. Not yet: USB printers
    # through ipp-usb, whose NixOS module makes Avahi announce this computer's
    # name and addresses on the network (see docs/privacy.md).
    services.printing.enable = true;

    # Firmware updates for the motherboard, drives and accessories (LVFS).
    # Checked only when asked (Settings > Updates, or fwupdmgr), not on a timer.
    services.fwupd.enable = true;
    systemd.timers.fwupd-refresh.wantedBy = lib.mkForce [ ];

    # Programs downloaded from websites (built for other Linux systems)
    # look for their loader and libraries in the usual places, which NixOS
    # doesn't have. nix-ld provides them, with NixOS's default set of
    # common libraries.
    programs.nix-ld.enable = true;

    environment.systemPackages = with pkgs; [ git rsync htop pciutils usbutils ];
  };
}
