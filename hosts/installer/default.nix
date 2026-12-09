# The Brasa installer ISO: a small live system that boots straight into the
# installer, full screen on the cage kiosk compositor. No desktop, no Plasma.
# Build: ./nix.sh build 'path:.#nixosConfigurations.installer.config.system.build.isoImage'
{ lib, pkgs, modulesPath, brasaPkgs, brasaSource, ... }:
{
  imports = [ "${modulesPath}/installer/cd-dvd/installation-cd-minimal.nix" ];

  networking.hostName = "brasa-installer";
  # The latest kernel, as on Blaze: new GPUs (RX 9070 XT) need it for a display,
  # and it mounts the ext4 features current mkfs.ext4 turns on.
  boot.kernelPackages = pkgs.linuxPackages_latest;
  # ZFS (added by the NixOS installer base) doesn't build for the newest kernels,
  # and Brasa doesn't use it.
  boot.supportedFilesystems.zfs = lib.mkForce false;
  isoImage.volumeID = "BRASA";
  nix.settings.experimental-features = [ "nix-command" "flakes" ];

  # The installer only writes to disks when this marker exists (see ui/installer/src/run.rs).
  environment.etc."brasa-installer".text = "This system is the Brasa installer.\n";
  # The Brasa source the new system is built from (copied to /etc/brasa on the target).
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
    dosfstools
    e2fsprogs
    ntfs3g
    util-linux
  ];
}
