{
  description = "Brasa: a gaming OS family on NixOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      lib = nixpkgs.lib;
      pkgs = nixpkgs.legacyPackages.${system};

      # The Brasa source a new install is built from: everything needed to build
      # the system, and nothing else (no caches, screenshots or local hosts).
      brasaSource = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./flake.nix
          ./flake.lock
          ./keys.nix
          ./modules
          ./pkgs
          ./assets
          ./ui
          ./hosts/desktop
          ./hosts/blaze
          ./hosts/forge
        ];
      };

      # Where Brasa's releases are published (GitHub owner/name). Installed PCs
      # follow its releases (modules/desktop/updates.nix).
      brasaRepository = "aj23-code/brasa-os";

      specialArgs = { brasaPkgs = self.packages.${system}; inherit brasaSource brasaRepository; };

      # A Brasa desktop machine: the shared desktop OS plus its host file.
      mkHost = host: lib.nixosSystem {
        inherit system specialArgs;
        modules = [ ./modules/desktop ./hosts/${host} ];
      };
    in {
      # For installed PCs. Each keeps its own small flake in /etc/brasa that
      # takes one Brasa release as its input (written by the installer):
      #   inputs.brasa.url = "github:aj23-code/brasa-os/2026.12.27";
      #   nixosConfigurations.local = brasa.lib.mkSystem {
      #     modules = [ ./configuration.nix ./hardware.nix brasa.nixosModules.amd ];
      #   };
      # The release decides everything else, nixpkgs included (its flake.lock).
      lib.mkSystem = { modules }: lib.nixosSystem {
        inherit system specialArgs;
        modules = [ ./modules/desktop ] ++ modules;
      };
      nixosModules.amd = ./modules/hardware/amd.nix;
      nixosModules.intel = ./modules/hardware/intel.nix;
      nixosModules.nvidia = ./modules/hardware/nvidia.nix;

      # What ./cargo.sh builds the ui/ workspace with: the Rust toolchain plus the
      # system libraries the compositor links (udev, libinput, libseat, GBM, DRM).
      devShells.${system}.default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [ cargo rustc gcc pkg-config clippy ];
        buildInputs = with pkgs; [ udev libinput seatd libgbm libdrm libxkbcommon wayland linux-pam ];
      };

      packages.${system} = {
        brasa-ui = pkgs.callPackage ./pkgs/brasa-ui.nix { };
        brasa-wallpapers = pkgs.callPackage ./pkgs/brasa-wallpapers.nix { };
        brasa-cosmic-theme = pkgs.callPackage ./pkgs/brasa-cosmic-theme.nix { };
        brasa-test-page = pkgs.callPackage ./pkgs/brasa-test-page.nix { };
        xwayland-satellite = pkgs.callPackage ./pkgs/xwayland-satellite.nix { };
        cosmic-store = pkgs.callPackage ./pkgs/cosmic-store.nix { };
      };

      nixosConfigurations = {
        # The plain desktop (test VM) and the machines built on it.
        desktop = mkHost "desktop";
        blaze = mkHost "blaze";
        forge = mkHost "forge";
        # Forge on an Intel processor with an NVIDIA card (the planned Forge
        # PC): built in CI so the NVIDIA driver is checked and cached.
        forge-nvidia = (mkHost "forge").extendModules {
          modules = [ ./modules/hardware/intel.nix ./modules/hardware/nvidia.nix ];
        };

        # The installer ISO, and a test variant that installs by itself onto the
        # test VM's disk (serial brasa-test-disk) and nowhere else.
        installer = lib.nixosSystem {
          inherit system specialArgs;
          modules = [ ./hosts/installer ];
        };
        installer-test = lib.nixosSystem {
          inherit system specialArgs;
          modules = [ ./hosts/installer { boot.kernelParams = [ "brasa.autoinstall=1" ]; } ];
        };
        # The same, with disk encryption (test passphrase "brasa-test-pass").
        installer-test-encrypted = lib.nixosSystem {
          inherit system specialArgs;
          modules = [ ./hosts/installer { boot.kernelParams = [ "brasa.autoinstall=encrypt" ]; } ];
        };
      };
    };
}
