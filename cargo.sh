#!/usr/bin/env bash
# Run cargo for the ui/ workspace inside the Nix container, e.g.
#   ./cargo.sh check
#   ./cargo.sh test
#   ./cargo.sh run --bin kindling-gallery   (needs a display; use the VM instead)
# Build output and downloaded crates live in the Podman volume "brasa-cargo", not in
# the repo: nix copies the whole repo into its store on every evaluation, so a
# multi-GB target/ folder here would be copied each time.
# Remove the cache with: podman volume rm brasa-cargo
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMAGE="${BRASA_NIX_IMAGE:-docker.io/nixos/nix:latest}"

command -v podman >/dev/null || { echo "cargo.sh: podman not found" >&2; exit 1; }

exec podman run --rm \
    -v "$ROOT:/work" -w /work/ui \
    -v brasa-nix:/nix -v brasa-cargo:/cargo \
    -e "NIX_CONFIG=experimental-features = nix-command flakes" \
    -e CARGO_HOME=/cargo/home -e CARGO_TARGET_DIR=/cargo/target \
    "$IMAGE" \
    nix shell --inputs-from path:/work nixpkgs#cargo nixpkgs#rustc nixpkgs#gcc nixpkgs#pkg-config nixpkgs#clippy \
    -c cargo "$@"
