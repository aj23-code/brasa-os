#!/usr/bin/env bash
# Run nix inside a Podman container, so nothing is installed on this machine.
# Usage: ./nix.sh <nix args>        e.g. ./nix.sh flake check path:. --no-build
#        ./nix.sh --sh '<script>'   run a shell script in the same container (gets /dev/kvm if present)
# Env:   BRASA_NIX_IMAGE            override the container image
# The nix store is kept in the Podman volume "brasa-nix" (remove: podman volume rm brasa-nix).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMAGE="${BRASA_NIX_IMAGE:-docker.io/nixos/nix:latest}"

command -v podman >/dev/null || { echo "nix.sh: podman not found" >&2; exit 1; }

ARGS=(--rm -v "$ROOT:/work" -w /work -v brasa-nix:/nix
      -e "NIX_CONFIG=experimental-features = nix-command flakes")

if [[ ${1:-} == --sh ]]; then
    [[ -w /dev/kvm ]] && ARGS+=(--device /dev/kvm)
    exec podman run "${ARGS[@]}" "$IMAGE" sh -c "${2:?--sh needs a script}"
fi

exec podman run "${ARGS[@]}" "$IMAGE" nix "$@"
