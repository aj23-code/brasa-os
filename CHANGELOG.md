# Changelog

Documentation is kept current as the project changes: every change to behavior,
layout or workflow updates the README and gets an entry here.

## Unreleased - restart on NixOS

- Removed the Arch/mkosi prototype (`base/`, `handheld/`, `shared/`, `container/`, `packages/`, `build.sh`, CI scaffold, build output). It had only been verified under QEMU, never on the Ally X, and was never committed.
- Kept `deploy.sh`, `tools/steam_shortcut.py`, `.gitignore` and `config/local/authorized_keys`.
- Added the Blaze (gaming desktop) NixOS flake: shared `modules/common.nix`, `gaming.nix`, `amd.nix`, interim `desktop-plasma.nix`, `hosts/blaze/` (placeholder hardware file), `keys.nix`, and `nix.sh` (nix via Podman). AMD only. `flake.lock` pins nixpkgs `nixos-unstable` at 2026-12-01. `nix flake check path:. --no-build` passes; nothing built or booted.
- SSH moved to the optional `modules/ssh.nix` (`brasa.ssh.enable`, off by default; Blaze has none). Added `modules/display.nix`: high refresh, VRR and HDR notes plus `--hdr-enabled --adaptive-sync` for the Steam Gamescope session. Check still passes; untested on the real monitor.
- The Blaze system builds in full (`nixos-system-brasa-blaze-27.05.20261201.c555305`, kernel 7.3.7).
- VM boot test passes: serial login prompt, `Reached target Graphical Interface`, Display Manager started, and a screenshot of the Plasma/SDDM screen. `hosts/blaze` gains a `vmVariant` (4 GB, 4 cores, store as disk image, no shared directories) and `nix.sh` gains `--sh`. Known: `register-nix-paths.service` fails in the VM. Real hardware untested.
- Added `vm.sh` (boot the VM with VNC on localhost:5900, screenshots, serial log) and a Plymouth boot animation (`modules/plymouth.nix`, `pkgs/plymouth-brasa.nix`, `assets/plymouth/`). The VM reaches the Plasma login screen. The animation now shows in the VM. Cause of the earlier fallback to text: the VM's virtual `bochs` GPU was not in the initrd and loading `amdgpu` there took about 6 s, so Plymouth timed out; the VM variant now loads `bochs` and skips `amdgpu` (VM only).
- Boot is text-free: kernel and systemd messages and the cursor are off, and the boot menu is skipped (`boot.loader.timeout = 0`). Hold Space at power-on to open the menu (documented in the README, "Boot menu"). Splash wordmark is now "Brasa" with a loading wheel at the bottom.
- The VM (only) has a test password for `brasauser`, set in `hosts/blaze/default.nix`, so the desktop can be tried over VNC. Real installs still have no default password.
- Fixed the Avahi option names (`services.avahi.settings.publish`).
- OS logo chosen: the "coal" hexagon with a glowing core (`assets/branding/brasa-mark.svg`). The boot animation says only "Brasa"; the edition name (Blaze, Spark) appears once the OS is up (About, `os-release`). The launcher gets its own icon.
- Decided: one compositor with separate shells (desktop for Blaze and Forge, game shell for Spark), all in this repo; desktop work starts in a later session (README, Direction).
- Planned: a Brasa installer ISO with erase, install-alongside and manual-partitioning options (README, Direction).
- Direction changes: NixOS base; Blaze (desktop) first; Hearth dropped (docked Spark covers the living room); optional save-store server; custom launcher and input layer on the handheld.
