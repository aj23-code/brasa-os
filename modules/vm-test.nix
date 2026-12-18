# Settings for the QEMU test VM only (`system.build.vm`, see vm.sh). Everything
# here sits under virtualisation.vmVariant, so a real install gets none of it:
# no test password, no autologin, no test hardware.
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
    # The VM logs straight into the Brasa session.
    services.greetd.settings.initial_session = {
      user = config.brasa.user;
      command = "brasa-session";
    };
    # Show the journal on the serial console (./vm.sh log) to debug the session.
    services.journald.settings.Journal = {
      ForwardToConsole = true;
      TTYPath = "/dev/ttyS0";
      MaxLevelConsole = "info";
    };
    # With vm.sh's virtual GPU, wgpu's Vulkan path (Venus) smears changing text in
    # Kindling's panels; its OpenGL path (virgl) is the mature one. Without a GPU
    # the session switches iced to its CPU renderer instead (brasa-session.nix).
    environment.sessionVariables.WGPU_BACKEND = "gl";
    # Test hardware for the bar's status menus, a sound card,
    # and simulated Wi-Fi (the kernel's mac80211_hwsim makes two radios: wlan0
    # for NetworkManager, wlan1 broadcasting two test networks through hostapd).
    # QEMU's VMware mouse (vmport) otherwise takes the pointer and its events
    # never reach the Brasa session; with it off, VNC clicks go through the
    # USB tablet (tools/vnc-input.py relies on this).
    virtualisation.qemu.options = [
      "-machine vmport=off"
      "-audiodev none,id=snd0"
      "-device intel-hda"
      "-device hda-duplex,audiodev=snd0"
    ];
    boot.kernelModules = [ "mac80211_hwsim" ];
    networking.networkmanager.unmanaged = [ "interface-name:wlan1*" ];
    # NixOS's VM layer turns the Wi-Fi supplicant off (VMs have no Wi-Fi), at a
    # priority above mkForce; the simulated radios need it back.
    networking.wireless.enable = (lib.mkOverride 9 true);
    services.hostapd = {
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
    networking.interfaces = {
      wlan1.ipv4.addresses = [ { address = "10.42.0.1"; prefixLength = 24; } ];
      wlan1-1.ipv4.addresses = [ { address = "10.43.0.1"; prefixLength = 24; } ];
    };
    networking.firewall.trustedInterfaces = [ "wlan1" "wlan1-1" ];
    services.dnsmasq = {
      enable = true;
      resolveLocalQueries = false;
      settings = {
        port = 0;
        interface = [ "wlan1" "wlan1-1" ];
        bind-dynamic = true;
        dhcp-range = [ "10.42.0.10,10.42.0.100,12h" "10.43.0.10,10.43.0.100,12h" ];
      };
    };
    # wlr-randr shows and changes the session's screens from a terminal
    # (wlr-output-management), to compare with Settings' Displays page.
    environment.systemPackages = [ pkgs.wlr-randr ];

    # A pretend network printer for Settings > Printers: CUPS's ippeveprinter
    # announces "Brasa Test Printer" over DNS-SD (Avahi publishes it in the VM
    # only) and keeps what it is sent in /var/lib/brasa-test-printer.
    services.avahi.settings.publish."disable-publishing" = lib.mkForce false;
    # Its address too, so the printer can be resolved (a real printer announces its own).
    services.avahi.settings.publish."publish-addresses" = lib.mkForce true;
    services.avahi.publish = { enable = true; userServices = true; };
    systemd.services.brasa-test-printer = {
      wantedBy = [ "multi-user.target" ];
      after = [ "avahi-daemon.service" ];
      serviceConfig = {
        StateDirectory = "brasa-test-printer";
        ExecStart = "${pkgs.cups}/bin/ippeveprinter -k -p 8631 -d /var/lib/brasa-test-printer -M Brasa -m 'Test Printer' -f application/pdf,image/pwg-raster,image/urf 'Brasa Test Printer'";
      };
    };
  };
}
