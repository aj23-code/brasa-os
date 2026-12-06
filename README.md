# Brasa

A personal gaming OS family on NixOS. The Arch/mkosi prototype has been removed.

Design doc: https://claude.ai/artifact/SJYxMwU6tfmhRbZJnBw8mc

## Direction

- **Base:** NixOS, every device defined in this repo, pinned by `flake.lock` to a tested `nixos-unstable` commit.
- **Editions:** Blaze (gaming desktop) first, as the baseline the others follow. Spark (ROG Ally X; the docked Spark is the living-room device) follows. Forge (dev workstation) comes later. Hearth is dropped.
- **Desktop (one repo, built in a later session):** one custom compositor (Rust, Smithay) with separate shells on top, not a desktop stripped down for the handheld. Order: Blaze on Plasma as the interim desktop (now), then a kiosk-mode compositor shared by every edition, then the desktop shell for Blaze and Forge, then the controller-first game shell for Spark. Everything lives in this repo. Brasa only runs in a VM so far.
- **Handheld:** custom launcher with Steam as a shortcut inside it, plus our own input layer (planned on HHD) instead of Steam Input.
- **Installer (planned, after Blaze boots):** a Brasa installer ISO built from this flake, offering erase disk, install alongside, or manual partitioning, with optional disk encryption. Spark gets the same options, internal drive included; an external-only safe mode can stay available for testing builds. Until then, installs are manual (see below).
- **Save store (optional):** a separate server executable, deployable on Unraid, another NAS or a VPS. Without it, cloud saves are off and saves stay on the client. Unraid stays Unraid and is not part of this repo.

## Layout

```
flake.nix                 inputs and one nixosConfiguration per edition
keys.nix                  SSH public keys, used only when brasa.ssh.enable is set
modules/common.nix        user, Avahi, PipeWire, locale (shared by every edition)
modules/ssh.nix           optional key-only SSH (brasa.ssh.enable, off by default)
modules/gaming.nix        Steam, Gamescope, GameMode, Vulkan
modules/display.nix       high refresh / VRR / HDR notes + Gamescope session flags
modules/amd.nix           RDNA 4 / Ryzen: latest kernel, amdgpu in initrd, firmware, microcode
modules/desktop-plasma.nix  interim desktop (KDE Plasma on Wayland); replaced by our own shell later
hosts/blaze/              Blaze: imports the modules above
hosts/blaze/hardware.nix  PLACEHOLDER filesystems; replace on the real machine
assets/branding/          OS logo: the coal hexagon mark (first draft; wordmark and edition tag to come)
modules/plymouth.nix      boot animation (Brasa only) and quiet boot
pkgs/plymouth-brasa.nix   builds the Plymouth theme from assets/plymouth/
nix.sh                    runs nix in a Podman container (nothing installed on this machine)
vm.sh                     boots the Blaze VM with VNC and screenshots
deploy.sh, tools/         recomp deploy + Steam shortcut tool, carried over (to be retargeted at the launcher)
```

Blaze targets the Ryzen 5 7600X, 32 GB DDR5, RX 9070 XT, 2 TB NVMe. NVIDIA is out of scope for now.

## Check the configuration

```bash
./nix.sh flake check path:. --no-build
```

This evaluates the whole configuration without building or touching any disk. It needs Podman. The first run pulls the `nixos/nix` image and nixpkgs; the nix store lives in the Podman volume `brasa-nix` (`podman volume rm brasa-nix` to remove it). The `path:.` form is used so untracked files are visible to nix.

Status: evaluates cleanly and the full system builds (`./nix.sh build 'path:.#nixosConfigurations.blaze.config.system.build.toplevel' --no-link`, kernel 7.3.7, about 12.5 GB in the `brasa-nix` volume). Boots in a QEMU VM headless (`./nix.sh --sh '...'`, see CHANGELOG): reaches the Graphical Interface target and the Plasma/SDDM login screen. VM-only: store shipped as a disk image because virtiofsd can't run in rootless Podman; `register-nix-paths.service` fails in that VM. Not booted on real hardware.

## Working on look and flow in the VM

```bash
./vm.sh start      # build and boot Blaze in a VM; connect a VNC viewer to localhost:5900 (no password, localhost only)
./vm.sh shots 16 1 # save 16 screenshots, 1 s apart, to .cache/shots/ (catches the boot animation)
./vm.sh shot       # one screenshot
./vm.sh log        # serial console output
./vm.sh restart    # rebuild and reboot after changing the config (this drops your VNC connection)
./vm.sh stop
```

The VM is software-rendered and starts from a clean disk each time, so it can test look and flow but not HDR, VRR or GPU performance. To log in to the VM, the user is `brasauser` and the test password is set in `hosts/blaze/default.nix` (`virtualisation.vmVariant.users.users...initialPassword`). It exists only in the VM; a real install has no default password. A viewer is not installed by default; on Ubuntu, `sudo apt install remmina` or `tigervnc-viewer`.

The boot animation is a Plymouth theme (`assets/plymouth/`, `pkgs/plymouth-brasa.nix`, `modules/plymouth.nix`): the coal hexagon with a pulsing core and "brasa" under it. Status: it shows in the VM (hexagon, pulsing core, "Brasa", a loading wheel at the bottom, no boot text). In the VM only, the virtual `bochs` GPU is put in the initrd and `amdgpu` is left out of it; without that Plymouth waits 8 s for a screen and falls back to its plain text theme. On the real PC `amdgpu` is in the initrd, which has not been tried yet. The SeaBIOS and early-kernel lines you may glimpse in the VM come from QEMU's direct kernel boot, not from Brasa.

## Boot menu

Blaze boots straight to the animation with no menu (`boot.loader.timeout = 0`). To open the systemd-boot menu (older generations for rollback, other OSes), **hold Space** while the PC powers on, until the menu appears. Tapping other keys such as Down arrow also works on most firmware. Some firmware only reads the keyboard after its logo; if the menu doesn't show, hold the key from the moment you press power, or restart and try again.

To always show the menu, set `boot.loader.timeout` to a number of seconds (for example `5`) in `hosts/blaze/default.nix`. This applies to Blaze with a keyboard; Spark will need a controller-based way to reach it.

## SSH (off by default)

Blaze has no SSH server. To turn it on, set `brasa.ssh.enable = true;` in `hosts/blaze/default.nix` and paste your public key into `keys.nix`. It is key-only, root login is off, and there is no default password.

## High refresh, VRR and HDR

The OS provides a recent kernel, Mesa and Plasma 6 on Wayland, which support all three on the RX 9070 XT. The choices themselves are per-monitor runtime settings: System Settings > Display & Monitor (mode, refresh rate, Adaptive Sync "Automatic", HDR), checked with `kscreen-doctor -o`. The Steam Gamescope session starts with `--hdr-enabled --adaptive-sync`. HDR in Proton games is per game (`PROTON_ENABLE_HDR=1`), and a mode needs a DisplayPort/HDMI link with enough bandwidth. None of this has been tested on the real monitor.

## Installing on the PC (manual, destructive)

Not scripted on purpose: partitioning writes to a real disk, so you do it yourself, from the NixOS installer USB, and you choose the target disk.

1. Boot the installer, partition and mount the target disk (EFI partition at `/mnt/boot`, root at `/mnt`).
2. Replace `hosts/blaze/hardware.nix` with `nixos-generate-config --show-hardware-config --root /mnt`.
3. `nixos-install --flake .#blaze`
4. Set the user's password: `nixos-enter --root /mnt -c 'passwd brasauser'`

## Safety rules

- Flashing or partitioning a disk is always a manual step; tooling here never writes to physical disks.
- Nothing outside this project directory is touched (the Podman image and the `brasa-nix` volume live in Podman's own storage).
- ROMs, recomps and Switch dumps never go in the repo (see `.gitignore`).
