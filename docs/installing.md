# Installing and booting

The usual way to install is the Brasa installer: download `brasa-installer.iso` from the [latest release](https://github.com/aj23-code/brasa-os/releases/latest), write it to a USB stick, boot the PC from it and follow the installer. It has installed Blaze on a real desktop PC (AMD) as well as in the VM.

## Installing on the PC by hand (manual, destructive)

For cases the installer doesn't cover.

Not scripted on purpose: partitioning writes to a real disk, so you do it yourself, from the NixOS installer USB, and you choose the target disk.

1. Boot the installer, partition and mount the target disk (EFI partition at `/mnt/boot`, root at `/mnt`).
2. Replace `hosts/blaze/hardware.nix` with `nixos-generate-config --show-hardware-config --root /mnt`.
3. `nixos-install --flake .#blaze`
4. Set the user's password: `nixos-enter --root /mnt -c 'passwd brasauser'`

## Boot menu

Blaze boots straight to the animation with no menu (`boot.loader.timeout = 0`). Menu entries are named Brasa, not NixOS (`system.nixos.distroName` in `modules/desktop/base.nix`). The menu, when opened, lists the 5 most recent system versions, and a weekly clean-up (`brasa-prune-versions` timer, catching up after the PC was off) deletes older versions and frees the disk space. Both use `brasa.keepVersions` (default 5) in `modules/desktop/boot.nix`. To open the systemd-boot menu (older generations for rollback, other OSes), **hold Space** while the PC powers on, until the menu appears. Tapping other keys such as Down arrow also works on most firmware. Some firmware only reads the keyboard after its logo; if the menu doesn't show, hold the key from the moment you press power, or restart and try again.

To always show the menu, set `boot.loader.timeout` to a number of seconds (for example `5`) in `hosts/blaze/default.nix`. This applies to Blaze with a keyboard; Spark will need a controller-based way to reach it.

## SSH (off by default)

Blaze has no SSH server. To turn it on, set `brasa.ssh.enable = true;` in `hosts/blaze/default.nix` and paste your public key into `keys.nix`. It is key-only, root login is off, and there is no default password.
