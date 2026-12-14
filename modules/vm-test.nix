# Settings for the QEMU test VM only (`system.build.vm`, see vm.sh). Everything
# here sits under virtualisation.vmVariant, so a real install gets none of it:
# no test password, no autologin, no Kindling test panels.
{ config, lib, pkgs, brasaPkgs, ... }:
{
  virtualisation.vmVariant = {
    virtualisation = {
      memorySize = 4096;
      cores = 4;
      # virtiofsd cannot run inside rootless Podman, so ship the store as a disk
      # image and share no host directories.
      useNixStoreImage = true;
      sharedDirectories = lib.mkForce { };
    };

    # The VM adds a serial console, which makes Plymouth fall back to text mode.
    boot.kernelParams = [ "plymouth.ignore-serial-consoles" ];
    # The VM's display is the virtual "bochs" GPU, which must be in the initrd or
    # Plymouth waits 8 s and gives up. Real GPU drivers are dropped there.
    # (qemu-vm's own modules are kept.)
    boot.initrd.kernelModules = lib.mkForce [
      "bochs"
      "virtio_gpu" # when vm.sh gives the VM this machine's GPU
      "dm_mod"
      "virtio_balloon"
      "virtio_console"
      "virtio_rng"
    ];

    # Test login so the desktop can be tried; real installs have no default password.
    users.users.${config.brasa.user}.initialPassword = "brasa";
    services.displayManager.autoLogin = lib.mkIf (config.brasa.session == "plasma") {
      enable = true;
      user = config.brasa.user;
    };
    # The Brasa session logs in straight away too, then starts the test bar and
    # dock and a terminal.
    services.greetd.settings.initial_session = lib.mkIf (config.brasa.session == "brasa") {
      user = config.brasa.user;
      command = "brasa-session";
    };
    # Show the journal on the serial console (./vm.sh log) to debug the session.
    services.journald.settings.Journal = lib.mkIf (config.brasa.session == "brasa") {
      ForwardToConsole = true;
      TTYPath = "/dev/ttyS0";
      MaxLevelConsole = "info";
    };
    # With vm.sh's virtual GPU, wgpu's Vulkan path (Venus) smears changing text in
    # Kindling's panels; its OpenGL path (virgl) is the mature one. Without a GPU
    # the session switches iced to its CPU renderer instead (brasa-session.nix).
    environment.sessionVariables.WGPU_BACKEND = lib.mkIf (config.brasa.session == "brasa") "gl";
    # Test hardware for the bar's status menus, Brasa session only: a sound card,
    # and simulated Wi-Fi (the kernel's mac80211_hwsim makes two radios: wlan0
    # for NetworkManager, wlan1 broadcasting two test networks through hostapd).
    # QEMU's VMware mouse (vmport) otherwise takes the pointer and its events
    # never reach the Brasa session; with it off, VNC clicks go through the
    # USB tablet (tools/vnc-input.py relies on this).
    virtualisation.qemu.options = lib.mkIf (config.brasa.session == "brasa") [
      "-machine vmport=off"
      "-audiodev none,id=snd0"
      "-device intel-hda"
      "-device hda-duplex,audiodev=snd0"
    ];
    boot.kernelModules = lib.mkIf (config.brasa.session == "brasa") [ "mac80211_hwsim" ];
    networking.networkmanager.unmanaged = lib.mkIf (config.brasa.session == "brasa") [ "interface-name:wlan1*" ];
    # NixOS's VM layer turns the Wi-Fi supplicant off (VMs have no Wi-Fi), at a
    # priority above mkForce; the simulated radios need it back.
    networking.wireless.enable = lib.mkIf (config.brasa.session == "brasa") (lib.mkOverride 9 true);
    services.hostapd = lib.mkIf (config.brasa.session == "brasa") {
      enable = true;
      radios.wlan1 = {
        band = "2g";
        channel = 6;
        countryCode = "US";
        networks.wlan1 = {
          ssid = "Brasa Test";
          # mac80211_hwsim's second radio has this address.
          bssid = "02:00:00:00:01:00";
          authentication.mode = "none";
        };
        networks.wlan1-1 = {
          ssid = "Brasa Secure";
          bssid = "02:00:00:00:01:01";
          authentication = {
            mode = "wpa2-sha256";
            wpaPassword = "brasa-test-wifi";
          };
        };
      };
    };
    # Addresses for whoever joins the test networks (no DNS, only DHCP).
    networking.interfaces = lib.mkIf (config.brasa.session == "brasa") {
      wlan1.ipv4.addresses = [ { address = "10.42.0.1"; prefixLength = 24; } ];
      wlan1-1.ipv4.addresses = [ { address = "10.43.0.1"; prefixLength = 24; } ];
    };
    networking.firewall.trustedInterfaces = lib.mkIf (config.brasa.session == "brasa") [ "wlan1" "wlan1-1" ];
    services.dnsmasq = lib.mkIf (config.brasa.session == "brasa") {
      enable = true;
      resolveLocalQueries = false;
      settings = {
        port = 0;
        interface = [ "wlan1" "wlan1-1" ];
        bind-dynamic = true;
        dhcp-range = [ "10.42.0.10,10.42.0.100,12h" "10.43.0.10,10.43.0.100,12h" ];
      };
    };
    brasa.compositor.panels = [
      "kindling-panel-test bar"
      "kindling-panel-test dock"
      "kindling-panel-test notifications"
    ];
    brasa.compositor.startup = [ "foot" ];

    # Kindling test panels on Plasma: the menu bar, the dock (above Plasma's own
    # panel) and the component gallery. (Plasma reads these; the Brasa session
    # starts brasa.compositor.startup instead.)
    # wlr-randr shows and changes the Brasa session's screens from a terminal
    # (wlr-output-management), to compare with Settings' Displays page.
    environment.systemPackages = [ brasaPkgs.brasa-ui ] ++ lib.optional (config.brasa.session == "brasa") pkgs.wlr-randr;
    environment.etc = {
      "xdg/autostart/kindling-bar.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling test menu bar
        Exec=kindling-panel-test bar
        X-KDE-autostart-phase=2
      '';
      "xdg/autostart/kindling-dock.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling test dock
        Exec=env KINDLING_DOCK_MARGIN=68 kindling-panel-test dock
        X-KDE-autostart-phase=2
      '';
      "xdg/autostart/kindling-gallery.desktop".text = ''
        [Desktop Entry]
        Type=Application
        Name=Kindling gallery
        Exec=kindling-gallery
        X-KDE-autostart-phase=2
      '';
    };
  };
}
