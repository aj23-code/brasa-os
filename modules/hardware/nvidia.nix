{ config, lib, pkgs, ... }:
{
  # NVIDIA GeForce (GTX 16 and RTX 20 series and newer): NVIDIA's open kernel
  # driver, which NVIDIA recommends for these cards, with what a Wayland
  # compositor needs (kernel modesetting; the framebuffer comes with it).
  # Brasa's compositor offers explicit sync (linux-drm-syncobj), which this
  # driver relies on for games and Xwayland apps to draw without flicker.
  # Older cards (GTX 10 series and before) need the closed driver: not
  # covered yet. Laptops with two GPUs (Optimus) aren't either.

  # The driver is built for the long-term kernel; the newest kernel (which
  # the AMD module picks, for an AMD processor) can be ahead of it.
  boot.kernelPackages = lib.mkOverride 90 pkgs.linuxPackages;

  # NVIDIA's driver libraries and tools are unfree (the kernel part is open).
  brasa.unfreePackages = [ "nvidia-x11" "nvidia-settings" "nvidia-persistenced" ];

  # Early in boot, so the boot animation shows on the NVIDIA card's screens
  # (as amdgpu does in the AMD module).
  boot.initrd.kernelModules = [ "nvidia" "nvidia_modeset" "nvidia_uvm" "nvidia_drm" ];

  # Loads the NVIDIA driver (the name is historical: no X server runs).
  services.xserver.videoDrivers = [ "nvidia" ];
  hardware.nvidia = {
    open = true;
    modesetting.enable = true;
    # Saves video memory across sleep, so apps survive suspend.
    powerManagement.enable = true;
    package = config.boot.kernelPackages.nvidiaPackages.stable;
  };

  # Hardware video decoding (browsers, video players) through VA-API.
  hardware.graphics.extraPackages = [ pkgs.nvidia-vaapi-driver ];
  environment.sessionVariables = {
    LIBVA_DRIVER_NAME = "nvidia";
    NVD_BACKEND = "direct";
  };
  hardware.enableRedistributableFirmware = true;
}
