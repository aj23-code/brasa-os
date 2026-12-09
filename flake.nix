{
  description = "Brasa: a personal gaming OS family on NixOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      mkHost = host: nixpkgs.lib.nixosSystem {
        inherit system;
        specialArgs = { brasaPkgs = self.packages.${system}; };
        modules = [ ./modules/desktop ./hosts/${host} ];
      };
    in {
      packages.${system}.kindling-panel-test = pkgs.callPackage ./pkgs/kindling-panel-test.nix { };

      # The plain desktop (test VM) and the machines built on it.
      nixosConfigurations.desktop = mkHost "desktop";
      nixosConfigurations.blaze = mkHost "blaze";
    };
}
