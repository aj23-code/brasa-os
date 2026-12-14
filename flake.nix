{
  description = "Brasa: a personal gaming OS family on NixOS";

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
        ];
      };

      specialArgs = { brasaPkgs = self.packages.${system}; inherit brasaSource; };

      # A Brasa desktop machine: the shared desktop OS plus its host file.
      mkHost = host: lib.nixosSystem {
        inherit system specialArgs;
        modules = [ ./modules/desktop ./hosts/${host} ];
      };
    in {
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
      };

      nixosConfigurations = {
        # The plain desktop (test VM) and the machines built on it.
        desktop = mkHost "desktop";
        blaze = mkHost "blaze";
        # The plain desktop on Brasa's own compositor instead of Plasma (test VM:
        # BRASA_VM_HOST=desktop-brasa ./vm.sh start).
        desktop-brasa = mkHost "desktop-brasa";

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
      }
      # A PC installed by the Brasa installer builds itself from hosts/local,
      # which the installer writes into its copy of this repo at /etc/brasa.
      // lib.optionalAttrs (builtins.pathExists ./hosts/local) { local = mkHost "local"; };
    };
}
