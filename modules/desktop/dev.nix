# Developer tools: Forge (or any Brasa desktop that wants them).
# Chosen with the user (2027-01-02): the Zed editor; Rust, Python,
# JavaScript/TypeScript, C/C++ and Go ready system-wide, each with its
# language server so Zed has completion out of the box; Podman for
# containers; Git with the GitHub CLI and delta. Projects can still pin
# their own tools in a flake dev shell (`nix develop`), as Brasa's repo
# does. Programs built for other Linux systems (pip wheels, npm packages
# with native code, language servers Zed downloads) run through nix-ld,
# which every Brasa desktop has (base.nix).
{ config, lib, pkgs, ... }:
{
  options.brasa.dev.enable = lib.mkEnableOption "developer tools (Zed, compilers, containers)";

  config = lib.mkIf config.brasa.dev.enable {
    environment.systemPackages = with pkgs; [
      zed-editor

      # Rust
      cargo
      rustc
      rustfmt
      clippy
      rust-analyzer

      # Python
      python3
      uv

      # JavaScript / TypeScript
      nodejs
      pnpm

      # C / C++ (clangd and clang-format from clang-tools; gcc compiles)
      gcc
      gdb
      gnumake
      cmake
      ninja
      pkg-config
      clang-tools

      # Go
      go
      gopls

      # Git
      gh
      delta

      # Containers
      podman-compose
    ];

    # delta shows git diffs (diff, log -p, show), with syntax colours and
    # n/N to jump between files.
    programs.git = {
      enable = true;
      config = {
        core.pager = "delta";
        interactive.diffFilter = "delta --color-only";
        delta.navigate = true;
        merge.conflictStyle = "zdiff3";
      };
    };

    # Podman runs containers without root; `docker` is Podman under the
    # usual name, so docker commands and compose files work as they are.
    virtualisation.podman = {
      enable = true;
      dockerCompat = true;
      defaultNetwork.settings.dns_enabled = true;
    };
  };
}
