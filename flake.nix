{
  description = "Brasa: a personal gaming OS family on NixOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      mkHost = host: nixpkgs.lib.nixosSystem {
        inherit system;
        modules = [ ./modules/common.nix ./modules/ssh.nix ./hosts/${host} ];
      };
    in {
      nixosConfigurations.blaze = mkHost "blaze";
    };
}
