#!/usr/bin/env bash
# Boot the Blaze VM in Podman for look-and-flow work.
# Usage: ./vm.sh start             build and boot the VM, then connect a VNC viewer to localhost:5900
#        ./vm.sh restart           stop, rebuild and boot again (after changing the config)
#        ./vm.sh shot [file]       save one screenshot (default .cache/shots/vm-<time>.png)
#        ./vm.sh shots [N] [SEC]   save N screenshots SEC seconds apart (default 20 x 2s), e.g. to catch the boot splash
#        ./vm.sh log               print the VM's serial console output
#        ./vm.sh stop
# Env:   BRASA_VNC_PORT            host port for VNC (default 5900, localhost only)
#        BRASA_VM_KERNEL_PARAMS    extra kernel command line for this boot, e.g. plymouth.debug=stream:/dev/ttyS0
# The VM is software-rendered and starts from a clean disk every time. It cannot test HDR, VRR or GPU performance.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMAGE="${BRASA_NIX_IMAGE:-docker.io/nixos/nix:latest}"
NAME=brasa-vm
PORT="${BRASA_VNC_PORT:-5900}"
TOOLS='nix shell --inputs-from path:/work nixpkgs#socat nixpkgs#netpbm -c'

die() { echo "vm.sh: $*" >&2; exit 1; }
command -v podman >/dev/null || die "podman not found"
running() { podman container exists "$NAME" 2>/dev/null; }

start() {
    running && die "already running (./vm.sh stop first, or ./vm.sh restart)"
    [[ -w /dev/kvm ]] || echo "warning: /dev/kvm not writable, the VM will be slow" >&2
    mkdir -p "$ROOT/.cache"
    local kvm=()
    [[ -w /dev/kvm ]] && kvm=(--device /dev/kvm)
    podman run -d --rm --name "$NAME" "${kvm[@]}" \
        -v "$ROOT:/work" -w /work -v brasa-nix:/nix \
        -e "NIX_CONFIG=experimental-features = nix-command flakes" \
        -e "QEMU_KERNEL_PARAMS=${BRASA_VM_KERNEL_PARAMS:-}" \
        -p "127.0.0.1:$PORT:5900" "$IMAGE" sh -c '
set -e
vm=$(nix build "path:/work#nixosConfigurations.blaze.config.system.build.vm" --no-link --print-out-paths)
nix shell --inputs-from path:/work nixpkgs#socat nixpkgs#netpbm -c true
cd /tmp
QEMU_OPTS="-display vnc=0.0.0.0:0 -monitor unix:/tmp/mon,server,nowait -serial file:/tmp/serial.log" exec "$vm"/bin/run-brasa-blaze-vm
' >/dev/null
    echo "Building and booting (the first time takes a while)..."
    for _ in $(seq 1 300); do
        running || die "VM container exited; run ./nix.sh build 'path:.#nixosConfigurations.blaze.config.system.build.vm' --no-link to see why"
        podman exec "$NAME" test -S /tmp/mon 2>/dev/null && { echo "VM is up. VNC: localhost:$PORT (no password)"; return; }
        sleep 5
    done
    die "timed out waiting for the VM"
}

shots() {
    running || die "not running (./vm.sh start)"
    local n="${1:-20}" sec="${2:-2}" dir="$ROOT/.cache/shots/$(date +%Y%m%d-%H%M%S)"
    mkdir -p "$dir"
    podman exec "$NAME" rm -rf /tmp/shots
    podman exec "$NAME" mkdir -p /tmp/shots
    podman exec "$NAME" $TOOLS sh -c "
for i in \$(seq 1 $n); do
    f=\$(printf '%02d' \$i)
    echo screendump /tmp/shots/\$f.ppm | socat - unix-connect:/tmp/mon >/dev/null
    sleep 0.3
    pnmtopng /tmp/shots/\$f.ppm > /tmp/shots/\$f.png 2>/dev/null || true
    sleep $sec
done"
    podman cp "$NAME:/tmp/shots/." "$dir/"
    rm -f "$dir"/*.ppm
    echo "$dir"
}

case "${1:-}" in
    start) start ;;
    restart) running && podman stop -t 3 "$NAME" >/dev/null; start ;;
    stop) running && podman stop -t 3 "$NAME" >/dev/null && echo stopped || echo "not running" ;;
    shot)
        out="${2:-$ROOT/.cache/shots/vm-$(date +%Y%m%d-%H%M%S).png}"
        mkdir -p "$(dirname "$out")"
        d="$(shots 1 0)"; mv "$d/01.png" "$out"; rmdir "$d"; echo "$out" ;;
    shots) shots "${2:-20}" "${3:-2}" ;;
    log) running || die "not running (./vm.sh start)"; podman exec "$NAME" cat /tmp/serial.log ;;
    *) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
