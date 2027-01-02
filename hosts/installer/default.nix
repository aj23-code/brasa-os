# The Brasa installer ISO: a small live system that boots straight into the
# installer, full screen on the cage kiosk compositor. No desktop, no Plasma.
# Build: ./nix.sh build 'path:.#nixosConfigurations.installer.config.system.build.isoImage'
{ config, lib, pkgs, modulesPath, brasaPkgs, brasaSource, brasaRepository, ... }:
let
  brasaGrubTheme = pkgs.callPackage ../../pkgs/grub-theme-brasa.nix { };
in
{
  # The binary cache too, so a new install downloads Brasa's programs.
  imports = [ "${modulesPath}/installer/cd-dvd/installation-cd-minimal.nix" ../../modules/binary-cache.nix ];

  networking.hostName = "brasa-installer";
  # The latest kernel, as on Blaze: the newest AMD graphics need it for a display,
  # and it mounts the ext4 features current mkfs.ext4 turns on.
  boot.kernelPackages = pkgs.linuxPackages_latest;
  # ZFS (added by the NixOS installer base) doesn't build for the newest kernels,
  # and Brasa doesn't use it.
  boot.supportedFilesystems.zfs = lib.mkForce false;
  isoImage.volumeID = "BRASA";
  # "Brasa … Installer" in the ISO's boot menu, and brasa-installer….iso as the file name.
  system.nixos.distroName = "Brasa";
  image.baseName = lib.mkForce "brasa-installer-${config.system.nixos.label}";
  # Brasa's look in the ISO's own boot menu instead of the NixOS theme.
  isoImage.grubTheme = brasaGrubTheme;
  isoImage.efiSplashImage = "${brasaGrubTheme}/background.png";
  isoImage.splashImage = "${brasaGrubTheme}/background.png";
  nix.settings.experimental-features = [ "nix-command" "flakes" ];

  # The installer only writes to disks when this marker exists (see ui/installer/src/run.rs).
  environment.etc."brasa-installer".text = "This system is the Brasa installer.\n";
  # Where the newest release is looked up: a new PC runs it and follows
  # Brasa's releases from then on (its /etc/brasa flake names the release).
  environment.etc."brasa-repository".text = brasaRepository;
  # The ISO's own Brasa, for the automated VM tests (brasa.autoinstall),
  # which install it instead of a release.
  environment.etc."brasa-source".source = brasaSource;

  hardware.graphics.enable = true;
  networking.networkmanager.enable = true;
  networking.wireless.enable = lib.mkForce false;

  services.cage = {
    enable = true;
    user = "root";
    program = lib.getExe' brasaPkgs.brasa-ui "brasa-installer";
  };
  # Restart the installer if it closes, rather than leaving a black screen.
  systemd.services."cage-tty1".serviceConfig.Restart = "always";

  environment.systemPackages = with pkgs; [
    brasaPkgs.brasa-ui
    cryptsetup
    curl
    jq
    dosfstools
    e2fsprogs
    ntfs3g
    util-linux
  ];
}
