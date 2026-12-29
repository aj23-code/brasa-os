# Brasa's own UI programs, built from the ui/ workspace:
#   brasa-installer       the installer (runs on the installer ISO)
#   kindling-panel-test   test menu bar and dock on Plasma (test VM only)
#   kindling-gallery      every Kindling component, dark and light (test VM only)
#   brasa-compositor      Brasa's Wayland compositor (the Brasa session, modules/desktop/brasa-session.nix)
#   brasa-status          what the status menus see (network, Bluetooth, sound, battery, media), and their actions
#   brasa-portal          Brasa's xdg-desktop-portal backend (Settings: Kindling's look), and the GTK, Qt, KDE and COSMIC themes
#   brasa-lock            the lock screen (session lock, PAM); brasa-lockd starts it when the session should lock
#   brasa-greeter         the login screen (greetd, inside the compositor's kiosk mode)
#   brasa-polkit-agent    the session's polkit agent; brasa-admin-prompt asks for the password
#   brasa-keyring-agent   answers oo7's keyring prompts; brasa-keyring-prompt asks for the keyring's password
#   brasa-settings        Brasa Settings
#   brasa-viewer          Brasa's image viewer (Image Viewer)
#   brasa-calculator      Brasa's calculator (Calculator)
{
  lib,
  rustPlatform,
  makeWrapper,
  pkg-config,
  wayland,
  libxkbcommon,
  udev,
  libinput,
  seatd,
  libgbm,
  libdrm,
  vulkan-loader,
  libGL,
  inter,
  google-fonts,
  util-linux,
  ntfs3g,
  e2fsprogs,
  dosfstools,
  cryptsetup,
  wireplumber,
  linux-pam,
  xkeyboard_config,
}:

let
  spaceGrotesk = google-fonts.override { fonts = [ "SpaceGrotesk" ]; };
  runtimeLibs = lib.makeLibraryPath [ wayland libxkbcommon vulkan-loader libGL ];
  # One line, so it can sit in the middle of a wrapProgram command.
  fonts = "--set-default KINDLING_FONT ${inter}/share/fonts/truetype/Inter.ttc --set-default KINDLING_DISPLAY_FONT '${spaceGrotesk}/share/fonts/truetype/SpaceGrotesk[wght].ttf'";
in

rustPlatform.buildRustPackage {
  pname = "brasa-ui";
  version = "0.1.0";

  # Only the UI workspace and the logo it embeds.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../ui
      ../assets/branding
      ../assets/icons
    ];
  };
  cargoRoot = "ui";
  buildAndTestSubdir = "ui";
  cargoLock.lockFile = ../ui/Cargo.lock;
  cargoBuildFlags = [ "--workspace" ];
  # Runs every test: Kindling's contrast, size and motion checks, the panel's
  # hardware detection, the installer's disk plans and the compositor's layout,
  # shortcuts and title bars. A failure fails the build.
  cargoTestFlags = [ "--workspace" ];

  nativeBuildInputs = [ pkg-config makeWrapper ];
  # The compositor links the session, input and display libraries directly.
  # The lock screen checks passwords with PAM.
  buildInputs = [ wayland libxkbcommon udev libinput seatd libgbm libdrm linux-pam ];

  # Register brasa-portal with xdg-desktop-portal. The Brasa session starts it
  # (brasa-portal.service, which also writes the GTK and Qt themes); D-Bus
  # starts that same service if an app asks first.
  postInstall = ''
    mkdir -p $out/share/xdg-desktop-portal/portals $out/share/dbus-1/services
    cat > $out/share/xdg-desktop-portal/portals/brasa.portal <<EOF
    [portal]
    DBusName=org.freedesktop.impl.portal.desktop.brasa
    Interfaces=org.freedesktop.impl.portal.Settings
    EOF
    cat > $out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.brasa.service <<EOF
    [D-BUS Service]
    Name=org.freedesktop.impl.portal.desktop.brasa
    Exec=$out/bin/brasa-portal
    SystemdService=brasa-portal.service
    EOF
    # The keyring's prompts: oo7 hands them to org.kde.secretprompter when D-Bus
    # can start it (the Brasa session points oo7 at it, brasa-session.nix).
    cat > $out/share/dbus-1/services/org.kde.secretprompter.service <<EOF
    [D-BUS Service]
    Name=org.kde.secretprompter
    Exec=$out/bin/brasa-keyring-agent
    SystemdService=brasa-keyring-agent.service
    EOF
    # Brasa Settings in app lists (and its window known to the dock).
    mkdir -p $out/share/applications
    cat > $out/share/applications/brasa-settings.desktop <<EOF
    [Desktop Entry]
    Type=Application
    Name=Settings
    Comment=Displays, screen lock and more
    Exec=brasa-settings
    Icon=brasa-settings
    Categories=Settings;
    OnlyShowIn=Brasa;
    EOF
    # Brasa's image viewer, for pictures (the Brasa session makes it the default).
    cat > $out/share/applications/brasa-viewer.desktop <<EOF
    [Desktop Entry]
    Type=Application
    Name=Image Viewer
    Comment=Look at pictures, zoom in and step through a folder
    Exec=brasa-viewer %f
    Icon=brasa-viewer
    Categories=Graphics;Viewer;
    MimeType=image/jpeg;image/png;image/webp;image/gif;image/bmp;image/tiff;image/x-icon;image/x-tga;image/qoi;image/x-portable-anymap;
    EOF
    # Brasa's calculator.
    cat > $out/share/applications/brasa-calculator.desktop <<EOF
    [Desktop Entry]
    Type=Application
    Name=Calculator
    Comment=Sums, percentages and scientific maths
    Exec=brasa-calculator
    Icon=brasa-calculator
    Categories=Utility;Calculator;
    Keywords=maths;math;sum;add;scientific;
    EOF
    # The installer in app lists on the installer's own desktop.
    # No app entry for the installer: the installer ISO runs it on its own
    # (cage), and installed systems have nothing to install.
    # Brasa's app icons (assets/icons/apps): its own apps, and the ones the
    # session gives to COSMIC's Files and Store (modules/desktop/brasa-session.nix).
    for icon in $src/assets/icons/apps/*.svg; do
      install -Dm644 "$icon" "$out/share/icons/hicolor/scalable/apps/$(basename "$icon")"
    done
  '';

  # wayland, xkbcommon and the GPU libraries are loaded at runtime (dlopen). The
  # installer also gets the disk tools it calls.
  postFixup = ''
    # The compositor loads EGL at runtime and paints title bars in Inter.
    for bin in kindling-panel-test kindling-gallery brasa-compositor brasa-lock brasa-greeter brasa-admin-prompt brasa-keyring-prompt brasa-settings brasa-calculator; do
      wrapProgram $out/bin/$bin --prefix LD_LIBRARY_PATH : ${runtimeLibs} ${fonts}
    done
    # Settings names keyboard layouts from xkeyboard-config's list.
    wrapProgram $out/bin/brasa-settings --set-default BRASA_XKB_LIST ${xkeyboard_config}/share/X11/xkb/rules/evdev.lst
    # The bar's sound menu talks to PipeWire through WirePlumber's wpctl.
    for bin in kindling-panel-test brasa-status; do
      wrapProgram $out/bin/$bin --suffix PATH : ${lib.makeBinPath [ wireplumber ]}
    done
    wrapProgram $out/bin/brasa-installer --prefix LD_LIBRARY_PATH : ${runtimeLibs} ${fonts} \
      --prefix PATH : ${lib.makeBinPath [ util-linux ntfs3g e2fsprogs dosfstools cryptsetup ]}
  '';

  meta.mainProgram = "brasa-installer";
}
