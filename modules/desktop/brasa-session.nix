# The Brasa session: Brasa's own compositor (ui/compositor), its shell and
# apps. The only desktop: Plasma was removed on 2026-12-15.
#   brasa.compositor.panels      the shell's panels (bar, dock, notifications)
#   brasa.compositor.startup     other programs started with the session
#   brasa.loginSessions          the sessions the login screen offers
# Login is greetd with Brasa's login screen (brasa-greeter, in the compositor's
# kiosk mode); the lock screen is brasa-lock, started by brasa-lockd (and by
# the compositor after 5 minutes idle). Apps asking for administrator rights
# get brasa-admin-prompt through brasa-polkit-agent; saved passwords live in
# oo7's keyring, unlocked at login. Settings is brasa-settings (in brasa-ui);
# see docs/replacing-plasma.md for what is still to come.
{ config, lib, pkgs, brasaPkgs, ... }:
let
  cfg = config.brasa;
  appEntries = pkgs.callPackage ../../pkgs/brasa-app-entries.nix { };
  # The login screen: Brasa's compositor in kiosk mode showing brasa-greeter,
  # in the session's theme and wallpaper.
  greeter = pkgs.writeShellScript "brasa-greeter-session" ''
    export KINDLING_MODE=${cfg.compositor.theme}
    export BRASA_WALLPAPER=/run/current-system/sw/share/wallpapers/Brasa
    export XCURSOR_THEME=Bibata-Modern-Classic XCURSOR_SIZE=24 XCURSOR_PATH=/run/current-system/sw/share/icons
    export BRASA_XWAYLAND=0
    export BRASA_SESSIONS=${lib.escapeShellArg (lib.concatMapStringsSep ";" (s: "${s.name}=${s.command}") cfg.loginSessions)}
    if ! ls /dev/dri/renderD* >/dev/null 2>&1; then
      export ICED_BACKEND=tiny-skia
    fi
    exec ${pkgs.systemd}/bin/systemd-cat -t brasa-greeter brasa-compositor --tty --kiosk --spawn brasa-greeter
  '';
  # First, once the compositor has exported its environment to systemd and
  # D-Bus: start the session target, which brings up graphical-session.target
  # and so the user services that need a display (the portals).
  # brasa-lockd starts the lock screen when the session should lock;
  # brasa-polkit-agent asks for a password when an app needs admin rights.
  startup = [ "systemctl --user start brasa-session.target" "brasa-lockd" "brasa-polkit-agent" ] ++ cfg.compositor.startup;
  startArgs = lib.concatMapStringsSep " " (cmd: "--spawn ${lib.escapeShellArg cmd}") startup;
  # What to share, for xdg-desktop-portal-wlr, which gives one line per
  # choice ("Monitor: DP-1 <make and model>", "Window: <title> (<id>)") and
  # shares the line that comes back. With one choice, that one (the app has
  # already asked the person). Screens only: slurp dims every screen and the
  # one clicked is shared; the hovered screen is tinted in Kindling's ember
  # accent fill, with no outline. Windows: Brasa's share picker, a glass card
  # listing them by title. Escape shares nothing.
  screenPicker = pkgs.writeShellScript "brasa-screen-picker" ''
    choices=$(cat)
    if [ "$(printf '%s\n' "$choices" | grep -c .)" -le 1 ]; then
      printf '%s\n' "$choices"
      exit 0
    fi
    if printf '%s\n' "$choices" | grep -q '^Window: '; then
      printf '%s\n' "$choices" | ${brasaPkgs.brasa-ui}/bin/kindling-panel-test share-picker
      exit 0
    fi
    # slurp gives the screen's name; the portal wants its whole line back.
    name=$(${pkgs.slurp}/bin/slurp -o -r -f '%o' -w 0 -b 00000066 -s E8590C59) || exit 0
    printf '%s\n' "$choices" | ${pkgs.gawk}/bin/awk -v n="$name" '$1 == "Monitor:" && $2 == n { print; exit }'
  '';
  # Print: a screenshot of an area (drag to pick; Escape cancels); Shift+Print
  # (`screen`): every screen. Saved in Pictures/Screenshots, copied to the
  # clipboard, and announced in a notification.
  screenshot = pkgs.writeShellScriptBin "brasa-screenshot" ''
    PATH=${lib.makeBinPath [ pkgs.grim pkgs.slurp pkgs.wl-clipboard pkgs.libnotify pkgs.coreutils pkgs.xdg-user-dirs ]}:$PATH
    pictures=$(xdg-user-dir PICTURES 2>/dev/null || echo "$HOME/Pictures")
    dir="$pictures/Screenshots"
    mkdir -p "$dir"
    file="$dir/Screenshot $(date '+%Y-%m-%d %H-%M-%S').png"
    if [ "''${1:-area}" = screen ]; then
      grim "$file" || exit 1
    else
      # Dimmed screens; the area being picked is tinted in ember (no outline).
      area=$(slurp -d -w 0 -b 00000066 -s E8590C33) || exit 0
      grim -g "$area" "$file" || exit 1
    fi
    wl-copy --type image/png < "$file"
    notify-send -a Screenshots -i "$file" "Screenshot taken" "Copied, and saved in Pictures/Screenshots."
  '';
  session = pkgs.writeShellScriptBin "brasa-session" ''
    export XDG_SESSION_TYPE=wayland
    export XDG_CURRENT_DESKTOP=Brasa
    export XDG_SESSION_DESKTOP=brasa
    export XCURSOR_THEME=''${XCURSOR_THEME:-Bibata-Modern-Classic}
    export XCURSOR_SIZE=''${XCURSOR_SIZE:-24}
    export XCURSOR_PATH=''${XCURSOR_PATH:-$HOME/.icons:/run/current-system/sw/share/icons}
    export KINDLING_MODE=''${KINDLING_MODE:-${cfg.compositor.theme}}
    # Super+Enter's terminal unless one is chosen in Settings (Default apps).
    export BRASA_TERMINAL=''${BRASA_TERMINAL:-cosmic-term}
    export BRASA_WALLPAPER=''${BRASA_WALLPAPER:-/run/current-system/sw/share/wallpapers/Brasa}
    # No GPU render node (a VM without a GPU, a broken driver): Kindling apps draw
    # on the CPU. wgpu on Mesa's software Vulkan draws them half-finished under
    # load; iced's CPU renderer is reliable but has no transparency.
    if ! ls /dev/dri/renderD* >/dev/null 2>&1; then
      export ICED_BACKEND=''${ICED_BACKEND:-tiny-skia}
    fi
    # GTK 3 apps (Firefox) ask the portals, and so Brasa's settings portal,
    # instead of GNOME's settings store: title-bar buttons, dark or light.
    export GTK_USE_PORTAL=1
    # Wayland for apps that still default to X11.
    export MOZ_ENABLE_WAYLAND=1 NIXOS_OZONE_WL=1 QT_QPA_PLATFORM="wayland;xcb" SDL_VIDEODRIVER="wayland,x11"
    # Logging out (logind ending the session) sends everything in it SIGTERM:
    # this script outlives the compositor so it can stop the panels below.
    trap : TERM HUP
    # Logs go to the journal (journalctl -t brasa-compositor).
    ${pkgs.systemd}/bin/systemd-cat -t brasa-compositor brasa-compositor --tty --desktop ${startArgs}
    status=$?
    # The display is gone: stop the services that needed it.
    systemctl --user stop brasa-session.target
    exit $status
  '';
in
{
  options.brasa = {
    store.hiddenApps = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "com.valvesoftware.Steam" ];
      description = ''
        App IDs the Store doesn't offer: apps the system already has, so it
        doesn't show "Install" for them and nobody installs a second copy.
      '';
    };
    compositor.startup = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "kindling-panel-test bar" ];
      description = "Commands the Brasa session starts once the compositor is up.";
    };
    compositor.panels = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      # The shell's menu bar, dock and notification popups (still built as
      # the "panel-test" program from its first days), and the app menu kept
      # running in the background so it opens at once.
      default = [ "kindling-panel-test bar" "kindling-panel-test dock" "kindling-panel-test notifications" "kindling-panel-test apps-daemon" ];
      example = [ "kindling-panel-test bar" ];
      description = ''
        Shell panels (bar, dock, notification popups), each run as a systemd
        user service with the session and started again if it exits: a panel
        closes when its screen is turned off or unplugged, and comes back on
        another one.
      '';
    };
    loginSessions = lib.mkOption {
      type = lib.types.listOf (lib.types.submodule {
        options = {
          name = lib.mkOption { type = lib.types.str; description = "What the login screen calls it."; };
          command = lib.mkOption { type = lib.types.str; description = "The program that runs it (no ; or =)."; };
        };
      });
      default = [ ];
      description = ''
        Sessions the login screen offers, after the desktop (which is always
        first). With more than one, they are buttons under the login card,
        starting at each person's last (remembered in /var/lib/brasa-sessions).
      '';
    };
    compositor.theme = lib.mkOption {
      type = lib.types.enum [ "dark" "light" ];
      default = "dark";
      description = "Default Kindling theme for the compositor, shell and login screen; Settings (Appearance) overrides it for each user.";
    };
  };

  config = {
    environment.systemPackages = [
      brasaPkgs.brasa-ui
      brasaPkgs.brasa-test-page # Settings > Printers' test page
      brasaPkgs.brasa-wallpapers
      session
      brasaPkgs.xwayland-satellite # X11 apps (Steam, older programs); patched, pkgs/xwayland-satellite.nix
      pkgs.xrandr # the compositor makes the main display X11's primary monitor when it changes
      pkgs.grim # screenshots from the command line (wlr-screencopy)
      screenshot # Print and Shift+Print
      # Clipboard history (Super+V): cliphist keeps what is copied, fed by
      # wl-paste (brasa-clipboard-history below).
      pkgs.cliphist
      pkgs.wl-clipboard
      # Brasa's core apps: COSMIC's (in Kindling's colours, written by
      # brasa-portal through brasa-cosmic-theme), and Mission Center to see
      # what is running. Pictures open in Brasa's own viewer (brasa-ui);
      # PDFs in Firefox.
      pkgs.cosmic-files # files, and archives
      pkgs.cosmic-term # terminal (Super+Enter)
      pkgs.cosmic-edit # text editor
      pkgs.cosmic-player # music and videos
      pkgs.mission-center # system monitor
      brasaPkgs.cosmic-store # apps from Flathub (below); patched, pkgs/cosmic-store.nix
      # COSMIC's Files, Store and Terminal under Brasa's own icons: their app entries
      # again, pointing at the icons brasa-ui installs, taking precedence.
      # Other projects' apps under plain names and Brasa's icons (credited
      # in CREDITS.md), and tools that don't belong in the app menu hidden.
      (appEntries {
        id = "desktop";
        entries = [
          { src = "${pkgs.cosmic-files}/share/applications/com.system76.CosmicFiles.desktop"; name = "Files"; icon = "brasa-files"; }
          { src = "${brasaPkgs.cosmic-store}/share/applications/com.system76.CosmicStore.desktop"; name = "Store"; icon = "brasa-store"; }
          { src = "${pkgs.cosmic-term}/share/applications/com.system76.CosmicTerm.desktop"; name = "Terminal"; icon = "brasa-terminal"; }
          { src = "${pkgs.cosmic-edit}/share/applications/com.system76.CosmicEdit.desktop"; name = "Text Editor"; icon = "brasa-editor"; }
          { src = "${pkgs.cosmic-player}/share/applications/com.system76.CosmicPlayer.desktop"; name = "Media Player"; icon = "brasa-player"; }
          { src = "${pkgs.mission-center}/share/applications/io.missioncenter.MissionCenter.desktop"; name = "System Monitor"; icon = "brasa-monitor"; }
          # Firefox keeps its name (Mozilla's trademark) with Brasa's icon.
          { src = "${config.programs.firefox.package}/share/applications/firefox.desktop"; icon = "brasa-browser"; }
          # CUPS's web page ("Manage Printing"): Settings > Printers does its job.
          { src = "${pkgs.cups}/share/applications/cups.desktop"; hide = true; }
          # Command-line and setup tools.
          { src = "${pkgs.htop}/share/applications/htop.desktop"; hide = true; }
          { src = "${pkgs.libsForQt5.qt5ct}/share/applications/qt5ct.desktop"; hide = true; }
          { src = "${pkgs.qt6Packages.qt6ct}/share/applications/qt6ct.desktop"; hide = true; }
        ];
      })
      # Icons for other apps: Papirus, its folders in Ember's orange (brasa-portal
      # names Papirus-Dark or Papirus-Light to suit the mode). The pointer:
      # Bibata Modern Classic. Adwaita stays for the GNOME apps' own symbols.
      (pkgs.papirus-icon-theme.override { color = "orange"; })
      pkgs.bibata-cursors
      pkgs.adwaita-icon-theme
      pkgs.hicolor-icon-theme
      # GTK 3 apps' look: brasa-portal lays Kindling's colours over it.
      pkgs.adw-gtk3
    ];
    # What opens what, until someone picks otherwise in Settings (Default
    # apps, which writes ~/.config/mimeapps.list): the core apps, and Firefox
    # for the web and PDFs.
    xdg.mime.defaultApplications =
      let
        files = "com.system76.CosmicFiles.desktop";
        editor = "com.system76.CosmicEdit.desktop";
        player = "com.system76.CosmicPlayer.desktop";
        browser = "firefox.desktop";
        pictures = "brasa-viewer.desktop";
        each = app: types: lib.genAttrs types (_: app);
      in
      each files [ "inode/directory" ]
      // each editor [ "text/plain" "text/markdown" "application/json" "application/x-shellscript" "text/x-log" ]
      // each player [ "audio/mpeg" "audio/ogg" "audio/flac" "audio/x-wav" "audio/mp4" "audio/aac" "audio/opus" "video/mp4" "video/x-matroska" "video/webm" "video/ogg" "video/quicktime" "video/x-msvideo" ]
      // each pictures [ "image/jpeg" "image/png" "image/webp" "image/gif" "image/bmp" "image/tiff" "image/x-icon" "image/x-tga" "image/qoi" "image/x-portable-anymap" ]
      // each browser [ "text/html" "x-scheme-handler/http" "x-scheme-handler/https" "application/pdf" ];
    # Qt apps: qt5ct and qt6ct (QT_QPA_PLATFORMTHEME=qt5ct), set up by
    # brasa-portal with the Fusion style in Kindling's colours.
    qt = {
      enable = true;
      platformTheme = "qt5ct";
    };
    # Inter for Brasa itself; Noto for every script Inter lacks (Chinese,
    # Japanese, Korean and the rest, common in games, chat and stores) and
    # colour emoji.
    fonts.packages = [ pkgs.inter pkgs.noto-fonts pkgs.noto-fonts-cjk-sans pkgs.noto-fonts-color-emoji ];
    # Plasma linked these for its picker; the compositor reads them from here.
    environment.pathsToLink = [ "/share/wallpapers" "/share/icons" "/share/brasa" ];

    # Login: Brasa's login screen on greetd.
    services.greetd = {
      enable = true;
      settings.default_session = {
        command = "${greeter}";
        user = "greeter";
      };
    };
    brasa.loginSessions = lib.mkBefore [ { name = "Desktop"; command = "brasa-session"; } ];
    # Each person's last session (brasa_login::sessions): the login screen
    # writes it, and so do sessions switching to another (one file per
    # person; sticky, so people can only replace their own).
    systemd.tmpfiles.rules = [ "d /var/lib/brasa-sessions 1777 greeter greeter -" ];
    # The lock screen checks the password through PAM, under its own service.
    security.pam.services.brasa-lock = { };

    # Saved passwords (the Secret Service apps use: browsers, mail, Wi-Fi
    # tools): oo7's keyring, unlocked with the login password as the person
    # logs in on Brasa's login screen.
    services.oo7.enable = true;
    security.pam.services.greetd.oo7.enable = true;
    # When a keyring is locked anyway (its password was changed by an
    # administrator, or it was made with another one), oo7 asks through
    # Brasa's keyring prompt: brasa-keyring-agent owns org.kde.secretprompter,
    # the protocol oo7 uses for Plasma's prompt, and oo7 only uses it when its
    # own environment says KDE (set for oo7 alone, not the session; the
    # oo7-daemon entry with the user services below).
    services.dbus.packages = [ brasaPkgs.brasa-ui ];

    # What the bar's status menus read: battery and power modes, Bluetooth.
    # (NetworkManager and PipeWire come from base.nix.)
    services.upower.enable = true;
    # People's accounts for Settings' Users page (add, remove, name, picture,
    # password), changed through polkit and Brasa's admin prompt.
    services.accounts-daemon.enable = true;
    services.power-profiles-daemon.enable = lib.mkDefault true;
    hardware.bluetooth.enable = lib.mkDefault true;

    # The session's systemd user target: active while the compositor runs, and
    # with it graphical-session.target (portals and other display services
    # wait for that).
    # The panels, one service each (brasa-panel-0, -1, ...): they start with
    # the session target (after the compositor has exported the display to
    # systemd) and stop with it.
    systemd.user.services = lib.listToAttrs (lib.imap0 (i: cmd: lib.nameValuePair "brasa-panel-${toString i}" {
      description = "Brasa panel: ${cmd}";
      partOf = [ "brasa-session.target" ];
      wantedBy = [ "brasa-session.target" ];
      after = [ "brasa-session.target" ];
      path = [ "/run/current-system/sw" ];
      script = "exec ${cmd}";
      serviceConfig = {
        Restart = "always";
        RestartSec = 1;
      };
    }) cfg.compositor.panels) // {
      # Clipboard history: everything copied, kept by cliphist (its newest
      # 750 entries, in ~/.cache/cliphist) for the Super+V picker.
      brasa-clipboard-history = {
        description = "Brasa clipboard history (cliphist)";
        partOf = [ "brasa-session.target" ];
        wantedBy = [ "brasa-session.target" ];
        after = [ "brasa-session.target" ];
        path = [ pkgs.wl-clipboard pkgs.cliphist ];
        script = "exec wl-paste --watch cliphist store";
        serviceConfig = {
          Restart = "always";
          RestartSec = 1;
        };
      };
      # Brasa's portal (settings for apps) starts with the session rather than
      # when an app first asks, because it also writes the GTK and Qt themes
      # (brasa-services' app_themes) that apps read as they start.
      oo7-daemon.environment.XDG_CURRENT_DESKTOP = "KDE";
      # Started by D-Bus when oo7 first needs a password (the service file is
      # in brasa-ui); it starts brasa-keyring-prompt for each request.
      brasa-keyring-agent = {
        description = "Brasa keyring agent: asks for the keyring's password";
        environment.BRASA_KEYRING_PROMPT = "${brasaPkgs.brasa-ui}/bin/brasa-keyring-prompt";
        serviceConfig = {
          Type = "dbus";
          BusName = "org.kde.secretprompter";
          ExecStart = "${brasaPkgs.brasa-ui}/bin/brasa-keyring-agent";
          Restart = "on-failure";
        };
      };
      brasa-portal = {
        description = "Brasa portal: settings for apps, and GTK, Qt, KDE and COSMIC themes in Kindling's look";
        partOf = [ "brasa-session.target" ];
        wantedBy = [ "brasa-session.target" ];
        environment.BRASA_COSMIC_THEME = lib.getExe brasaPkgs.brasa-cosmic-theme;
        # GNOME's settings store, for GTK apps that read it (app_themes.rs).
        environment.BRASA_DCONF = lib.getExe pkgs.dconf;
        serviceConfig = {
          Type = "dbus";
          BusName = "org.freedesktop.impl.portal.desktop.brasa";
          ExecStart = "${brasaPkgs.brasa-ui}/bin/brasa-portal";
          Restart = "on-failure";
        };
      };
    };

    systemd.user.targets.brasa-session = {
      description = "Brasa session";
      bindsTo = [ "graphical-session.target" ];
      wants = [ "graphical-session-pre.target" ];
      after = [ "graphical-session-pre.target" ];
    };

    security.polkit.enable = true;
    services.dbus.enable = true;
    # Apps that draw their own title bars (Firefox, GTK and GNOME apps) show
    # minimise, maximise and close, like Brasa's own title bars. They ask
    # Brasa's settings portal (brasa-portal, below), which also tells them
    # dark or light, the accent colour and Brasa's GTK theme from Kindling;
    # GTK's own settings.ini is the fallback for apps that don't ask the portal
    # (adw-gtk3 in the session's default mode).
    environment.etc."xdg/gtk-3.0/settings.ini".text = ''
      [Settings]
      gtk-decoration-layout=appmenu:minimize,maximize,close
      gtk-theme-name=${if cfg.compositor.theme == "dark" then "adw-gtk3-dark" else "adw-gtk3"}
      gtk-icon-theme-name=${if cfg.compositor.theme == "dark" then "Papirus-Dark" else "Papirus-Light"}
      gtk-font-name=Inter 10.5
    '';
    environment.etc."xdg/gtk-4.0/settings.ini".text = ''
      [Settings]
      gtk-decoration-layout=appmenu:minimize,maximize,close
    '';
    # GTK reads GNOME's settings store (dconf) ahead of both when an app
    # brings GNOME's settings schemas (Firefox does), and its default there
    # is close only: the same layout as Brasa's default instead.
    programs.dconf = {
      enable = true;
      profiles.user.databases = [{
        settings."org/gnome/desktop/wm/preferences".button-layout = "appmenu:minimize,maximize,close";
      }];
    };
    # Apps to install: Flatpak with Flathub, through the COSMIC Store. Apps
    # install and update without changing the system, each in its own sandbox.
    # Administrators install without a password (Flatpak's own polkit rule
    # for the wheel group); others are asked through Brasa's admin prompt.
    services.flatpak.enable = true;
    # What the Store leaves out (brasa.store.hiddenApps; pkgs/cosmic-store.nix).
    environment.etc."brasa-store/hidden-apps".text = lib.concatMapStrings (app: "${app}\n") cfg.store.hiddenApps;
    # The web browser (and PDFs), without Mozilla's telemetry, studies, ads,
    # sponsored and recommended content, location lookups or preloaded
    # shortcut sites (docs/privacy.md). Kept, because they do something for
    # the person: Safe Browsing, Wi-Fi sign-in page detection, push
    # notifications for sites that ask, the video-call codec (OpenH264).
    programs.firefox = {
      enable = true;
      policies = {
        DisableTelemetry = true;
        DisableFirefoxStudies = true;
        DisablePocket = true;
        DontCheckDefaultBrowser = true;
        FirefoxHome = {
          SponsoredTopSites = false;
          SponsoredPocket = false;
          SponsoredStories = false;
          Pocket = false;
          Stories = false;
        };
        FirefoxSuggest = {
          SponsoredSuggestions = false;
          ImproveSuggest = false;
        };
        UserMessaging = {
          ExtensionRecommendations = false;
          FeatureRecommendations = false;
          MoreFromMozilla = false;
          UrlbarInterventions = false;
          SkipOnboarding = true;
        };
        Preferences = {
          # Working out the country from Mozilla's location service.
          "browser.region.network.url" = { Value = ""; Status = "locked"; };
          "browser.region.update.enabled" = { Value = false; Status = "locked"; };
          # The new tab's default shortcut sites, fetched before anyone asks.
          "browser.newtabpage.activity-stream.default.sites" = { Value = ""; Status = "default"; };
          "browser.topsites.useRemoteSetting" = { Value = false; Status = "locked"; };
          # Ads and sponsored placements in the new tab page.
          "browser.newtabpage.activity-stream.showSponsored" = { Value = false; Status = "locked"; };
          "browser.newtabpage.activity-stream.showSponsoredTopSites" = { Value = false; Status = "locked"; };
          "browser.newtabpage.activity-stream.unifiedAds.tiles.enabled" = { Value = false; Status = "locked"; };
          "browser.newtabpage.activity-stream.unifiedAds.spocs.enabled" = { Value = false; Status = "locked"; };
          # Coverage and usage pings outside telemetry.
          "toolkit.telemetry.coverage.opt-out" = { Value = true; Status = "locked"; };
          "toolkit.coverage.opt-out" = { Value = true; Status = "locked"; };
          "datareporting.usage.uploadEnabled" = { Value = false; Status = "locked"; };
        };
      };
    };
    systemd.services.brasa-flathub = {
      description = "Flathub as the app source, and Brasa's look for Flatpak apps";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      path = [ config.services.flatpak.package ];
      # Sandboxed apps see their own settings folders, not the person's, so
      # they may read the ones Brasa writes its look into (read-only): GTK 4
      # and libadwaita, COSMIC's theme, KDE's colours and qt5ct/qt6ct. Then
      # Flathub, once there is a network (tried again until it works).
      script = ''
        flatpak override --system \
          --filesystem=xdg-config/gtk-3.0:ro --filesystem=xdg-config/gtk-4.0:ro \
          --filesystem=xdg-config/cosmic:ro --filesystem=xdg-config/kdeglobals:ro \
          --filesystem=xdg-data/color-schemes:ro \
          --filesystem=xdg-config/qt5ct:ro --filesystem=xdg-config/qt6ct:ro \
          --talk-name=com.system76.CosmicSettingsDaemon
        flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
        # Its list of apps, which the Store shows: it can't fetch the
        # system-wide copy itself (brasa-flathub-refresh keeps it current).
        flatpak update --system --appstream flathub
      '';
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = 30;
      };
    };
    # Flathub's list of apps, fetched again once a day.
    systemd.services.brasa-flathub-refresh = {
      description = "Refresh Flathub's list of apps for the Store";
      after = [ "brasa-flathub.service" "network-online.target" ];
      wants = [ "network-online.target" ];
      path = [ config.services.flatpak.package ];
      script = "flatpak update --system --appstream flathub";
      serviceConfig.Type = "oneshot";
      startAt = "daily";
    };

    # Apps ask the desktop for settings, files and screen sharing through
    # portals. Settings come from Brasa's own portal (Kindling); files from
    # GTK's until Brasa has its own. Screen sharing (video calls, OBS) and
    # screenshots come from xdg-desktop-portal-wlr, which captures screens
    # through the compositor's wlr-screencopy and streams them over PipeWire.
    xdg.portal = {
      enable = true;
      extraPortals = [ pkgs.xdg-desktop-portal-gtk brasaPkgs.brasa-ui ];
      wlr = {
        enable = true;
        settings.screencast = {
          chooser_type = "dmenu";
          chooser_cmd = "${screenPicker}";
        };
      };
      config.common.default = [ "gtk" ];
      config.brasa = {
        default = [ "gtk" ];
        "org.freedesktop.impl.portal.Settings" = [ "brasa" ];
        "org.freedesktop.impl.portal.ScreenCast" = [ "wlr" ];
        "org.freedesktop.impl.portal.Screenshot" = [ "wlr" ];
        # Sandboxed apps' saved passwords, from oo7's keyring.
        "org.freedesktop.impl.portal.Secret" = [ "oo7-portal" ];
      };
    };
  };
}
