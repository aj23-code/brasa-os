# Working on Brasa

Everything runs in Podman containers, so nothing is installed on the host and nothing outside the project folder is touched.

## Safety rules

- Flashing or partitioning a disk is always a manual step; tooling here never writes to physical disks.
- Nothing outside this project directory is touched (the Podman image and the `brasa-nix` volume live in Podman's own storage).
- ROMs, recomps and Switch dumps never go in the repo (see `.gitignore`).

## Layout

```
flake.nix                 inputs; nixosConfigurations desktop, blaze, installer, installer-test (and local on an installed PC); the brasa-ui package
keys.nix                  SSH public keys, used only when brasa.ssh.enable is set
modules/desktop/          the Brasa desktop OS, shared by Blaze and Forge:
  default.nix             imports the parts below; lists the switches
  base.nix                user, NetworkManager, graphics, Avahi, PipeWire, locale
  boot.nix                boot animation (Brasa only), quiet boot, hidden boot menu
  brasa-session.nix       the desktop: Brasa's compositor, shell, login (greetd) and apps
  ssh.nix                 optional key-only SSH (brasa.ssh.enable, off by default)
  gaming.nix              brasa.gaming.enable: Steam, Gamescope (HDR, VRR), GameMode, MangoHud; game mode (off, for Spark)
  dev.nix                 brasa.dev.enable: developer tools (starting set)
modules/hardware/amd.nix  AMD Ryzen and Radeon: latest kernel, amdgpu in initrd, firmware, microcode
modules/vm-test.nix       test VM only: VM sizing, test password, autologin, Kindling test panels
hosts/desktop/            the plain desktop (no gaming, no dev tools): what the shell is designed and tested on
hosts/blaze/              Blaze: desktop + gaming + AMD
hosts/installer/          the installer ISO: boots straight into the installer on cage (no Plasma)
hosts/*/hardware.nix      PLACEHOLDER filesystems; replace Blaze's on the real machine
assets/branding/          OS logo: the coal hexagon mark (first draft; wordmark and edition tag to come)
assets/wallpapers/        six wallpapers, each a dark + light pair: Hearth/Daybreak (identity, SVG), Ember Orb
                          (3D render, JPEG), Glassfield, Contour, Halo, Afterglow (SVG)
assets/grub/              the installer ISO's boot menu theme
pkgs/plymouth-brasa.nix   builds the Plymouth theme from assets/plymouth/
pkgs/brasa-wallpapers.nix makes each wallpaper for every screen shape (one KDE wallpaper package each)
tools/render_wallpapers.py Blender script for the 3D wallpaper (Ember Orb); see its header to re-render
tools/gen_wallpapers.py   generates the abstract SVG wallpapers (edit it, not the SVGs)
tools/vnc-input.py        clicks, scrolls and types in the test VM over VNC (`tools/vnc-input.py click 20 14 scroll 600 400 5 type hello key Return`)
pkgs/grub-theme-brasa.nix builds the ISO's GRUB theme
ui/                       Rust workspace for Brasa's own UI (iced 0.14)
ui/kindling/              Kindling, the shared UI library: colour and glass tokens (dark + light), type scale,
                          spacing, radii, size modes (desk, handheld, and a large one, `couch`, in the code), icons and motion, all tested;
                          widgets, logo
ui/kindling/icons/phosphor/  vendored Phosphor icons (MIT, LICENSE inside): regular, bold, fill
ui/installer/             the Brasa installer: screens, disk probing, install plans, alongside safety checks (tested)
ui/compositor/            brasa-compositor, Brasa's Wayland compositor (Smithay): kiosk and desktop modes, Kindling title bars,
                          shadows, rounded corners and wallpaper; DRM/libinput or nested (see [desktop.md](desktop.md))
ui/services/              brasa-services: live system state for the shell's status menus (NetworkManager, BlueZ,
                          PipeWire via wpctl, UPower, power profiles, MPRIS, logind) and their actions; brasa-status CLI;
                          Brasa's notification server (org.freedesktop.Notifications) and Bluetooth pairing agent;
                          brasa-portal (settings portal), brasa-lockd (starts the lock screen when the session locks) and
                          brasa-polkit-agent (polkit agent: starts the admin prompt), brasa-keyring-agent (oo7's keyring
                          prompts: starts the keyring prompt); `keyring` talks to oo7's socket (new password, starting over)
ui/config/                brasa-config: Brasa's settings file (~/.config/brasa/settings.toml): idle times, display arrangements
ui/login/                 brasa-lock (lock screen: session lock, PAM), brasa-greeter (login screen on greetd) and
                          brasa-admin-prompt (password for administrator rights, through polkit's helper) and
                          brasa-keyring-prompt (the keyring's password, for oo7), one Kindling look
ui/panel-test/            throwaway test: menu bar, dock and notification popups as layer-shell panels (pill for Spark kept), and kindling-gallery,
                          a window showing every component in both themes (VM only)
pkgs/brasa-ui.nix         builds the ui/ workspace: installer, compositor, test panel, gallery (bundles Inter and Space Grotesk)
nix.sh                    runs nix in a Podman container (nothing installed on this machine)
cargo.sh                  runs cargo for ui/ in the container; build output in the Podman volume brasa-cargo
vm.sh                     boots a test VM (plain desktop by default, BRASA_VM_HOST=blaze for Blaze) with VNC and screenshots
deploy.sh, tools/         recomp deploy + Steam shortcut tool, carried over (to be retargeted at the launcher)
```
Brasa targets AMD Ryzen processors and AMD Radeon graphics. NVIDIA and Intel graphics are out of scope for now.

## Builds and releases

`.github/workflows/build.yml` runs on GitHub:

- **Every push and pull request:** Brasa's tests (`cargo test` in the dev shell), and Blaze, the plain desktop (Forge's base) and the installer ISO build, each on its own runner. A whole system is 7-10 GB; each runner first deletes preinstalled toolchains it doesn't need to make room.
- **Every push to main:** the same, then a release. Pushes and pull requests that only change text (any `.md` file, `docs/`, `LICENSE`) don't run at all, so they make no release.
- **Mondays at 06:00 UTC** (and Actions > Build > Run workflow): `nix flake update` first, then the same tests and builds against NixOS's newest packages. Only if everything passes does the new `flake.lock` get committed to main (by github-actions) and released. If nixpkgs hadn't changed, nothing is released.

Each release's notes list its changes: one line per commit since the previous release (a weekly NixOS update shows as "Weekly NixOS update: latest packages and security fixes"), which Settings > Updates also shows. Releases are tagged by date (`2026.12.26`, then `2026.12.26.2` the same day) and carry `brasa-installer.iso` under that fixed name, so the README's `releases/latest/download/brasa-installer.iso` link always points at the newest. Releases aren't marked pre-release: that link skips pre-releases. The ISO must stay under GitHub's 2 GiB file limit; the build checks.

Binary cache (Cachix, decided with the user 2027-01-02): every CI build pushes what it compiled to the `brasa-os` cache on Cachix (`cachix/cachix-action`, with the `CACHIX_AUTH_TOKEN` repository secret; pull requests only read). Cachix skips what NixOS's own cache already has, so it holds Brasa's own programs: the shell and compositor (`brasa-ui`), the patched xwayland-satellite and COSMIC Store, themes and wallpapers (plus small system pieces like config files). The installer ISO, its disk image, debug symbols and source bundles are left out (`pushFilter`): the first build pushed the 1.9 GB ISO, and with the free plan dropping the oldest paths first, one ISO a release would push out the programs. Installed PCs and the installer ISO use it through `modules/binary-cache.nix` (`extra-substituters` and the cache's public key), so installs and updates download them instead of compiling. What the cache doesn't have (a local change, `--override-input` to a checkout, or a release older than what Cachix keeps on the free plan's 5 GB) is still built on the PC.

### How installed PCs follow releases

An installed PC's `/etc/brasa` is its own small flake, written by the installer:

```nix
{
  inputs.brasa.url = "github:aj23-code/brasa-os/2026.12.27";   # the release it runs
  outputs = { brasa, ... }: {
    nixosConfigurations.local = brasa.lib.mkSystem {
      modules = [ ./configuration.nix ./hardware.nix brasa.nixosModules.amd ];
    };
  };
}
```

`configuration.nix` is the PC's settings (hostname, user, editions, language, keyboard) and `hardware.nix` comes from `nixos-generate-config`. Brasa's flake provides `lib.mkSystem` (the desktop OS plus the PC's modules) and `nixosModules.amd`; the release's own `flake.lock` decides nixpkgs, so a PC runs exactly what CI built and tested. The repository is named once, `brasaRepository` in `flake.nix`.

`brasa-update.service` (`modules/desktop/updates.nix`, started from Settings > Updates) asks the GitHub API for the newest release, saves its notes to `/var/lib/brasa-update/latest.json`, and if it's newer rewrites the `inputs.brasa.url` line, relocks and runs `nixos-rebuild boot`; on failure it puts `flake.nix` and `flake.lock` back. The installer looks up the newest release during the install (`/etc/brasa-repository` on the ISO). The automated VM test installs (`brasa.autoinstall`) use the ISO's own copy instead (`inputs.brasa.url = "path:./source"`, a copy in `/etc/brasa/source`), so what's being tested needn't be released; such a PC doesn't follow releases. A developer can point a PC at any branch or commit the same way and run `nixos-rebuild` by hand.

## Check the configuration

```bash
./nix.sh flake check path:. --no-build
```

This evaluates the whole configuration without building or touching any disk. It needs Podman. The first run pulls the `nixos/nix` image and nixpkgs; the nix store lives in the Podman volume `brasa-nix` (`podman volume rm brasa-nix` to remove it). The `path:.` form is used so untracked files are visible to nix.

Status: evaluates cleanly and the full system builds (`./nix.sh build 'path:.#nixosConfigurations.blaze.config.system.build.toplevel' --no-link`, kernel 7.3.7, Blaze's system is about 9.5 GB and the plain desktop about 7.4 GB). Boots in the test VM (below); not yet booted on real hardware.

## Working on look and flow in the VM

```bash
./vm.sh start      # build and boot the plain desktop in a VM (BRASA_VM_HOST=blaze for Blaze); connect a VNC viewer to localhost:5900 (no password, localhost only)
./vm.sh shots 16 1 # save 16 screenshots, 1 s apart, to .cache/shots/ (catches the boot animation)
./vm.sh shot       # one screenshot
tools/vnc-input.py click 24 14 sleep 1 type brasa key Return   # click and type in the VM (Brasa session)
./vm.sh log        # serial console output
./vm.sh restart    # rebuild and reboot after changing the config (this drops your VNC connection)
./vm.sh stop
```

Each `./vm.sh start` keeps only the VM it boots and garbage-collects the rest of the `brasa-nix` store, so old VM images (several GB each) don't pile up; build inputs are kept, so rebuilds stay fast. Don't run `nix-collect-garbage` by hand through `nix.sh`: it also deletes the container's own tools, which live in the same store. If the store ever breaks, `podman volume rm brasa-nix` and start again (everything in it can be rebuilt). The VM draws with this machine's GPU: `vm.sh` gives it a virtual GPU (virtio-gpu) that passes OpenGL (virgl) and Vulkan (Venus) through to the host card, preferring the AMD one (`BRASA_VM_GPU=/dev/dri/renderD…` picks another, `none` goes back to software rendering on a plain virtual VGA card). This is not PCI passthrough: the card stays with Ubuntu and nothing on the host is changed; it only needs the user to be able to open `/dev/dri/renderD*`. QEMU renders offscreen (`egl-headless`) and VNC shows the result; screenshots then come from VNC, since QEMU's own screen copy has no image with a GPU. In the VM, Kindling apps use wgpu's OpenGL path (`WGPU_BACKEND=gl`, set in `modules/vm-test.nix`): its Vulkan path over Venus smears changing text. The VM starts from a clean disk each time and still can't test HDR, VRR, real display output or true GPU performance. To log in to the VM, the user is `brasauser` and the test password is set in `modules/vm-test.nix`. It exists only in the VM; a real install has no default password. A viewer is not installed by default; on Ubuntu, `sudo apt install remmina` or `tigervnc-viewer`.

The boot animation is a Plymouth theme (`assets/plymouth/`, `pkgs/plymouth-brasa.nix`, `modules/plymouth.nix`): the coal hexagon with a pulsing core and "brasa" under it. Status: it shows in the VM (hexagon, pulsing core, "Brasa", a loading wheel at the bottom, no boot text). In the VM only, the virtual `bochs` GPU is put in the initrd and `amdgpu` is left out of it; without that Plymouth waits 8 s for a screen and falls back to its plain text theme. On the real PC `amdgpu` is in the initrd, which has not been tried yet. The SeaBIOS and early-kernel lines you may glimpse in the VM come from QEMU's direct kernel boot, not from Brasa.

## Installer test

```bash
./vm.sh install-test fresh   # build the test ISO, boot it under UEFI with a blank 64 GB disk
./vm.sh shots 10 30          # watch it install the plain desktop and restart into it
```

Status: erase-disk installs of the plain desktop work end to end in the VM, both plain and encrypted (partition, install over the network, restart, unlock at the boot prompt, log in). Install-alongside is implemented and unit-tested but not yet run in the VM; Wi-Fi can't be tested in the VM (it has no Wi-Fi card), so the Network step has only been checked by unit tests and its wired skip. `BRASA_ISO=installer-test-encrypted ./vm.sh install-test fresh` tests an encrypted install (passphrase `brasa-test-pass`, typed at boot). The test ISO (`installer-test`) installs by itself, but only onto a disk whose serial is `brasa-test-disk`, which only this VM has; on any other machine it does nothing on its own. `BRASA_ISO=installer ./vm.sh install-test` boots the normal ISO instead, to click through by VNC. The test disk lives in the Podman volume `brasa-vm-disks`. Outside the ISO (no `/etc/brasa-installer`), the installer runs in practice mode and never touches a disk.
