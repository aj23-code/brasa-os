#!/usr/bin/env bash
# Boot a Brasa VM in Podman for look-and-flow work (the plain desktop by default).
# Usage: ./vm.sh start             build and boot the VM, then connect a VNC viewer to localhost:5900
#        ./vm.sh restart           stop, rebuild and boot again (after changing the config)
#        ./vm.sh shot [file]       save one screenshot (default .cache/shots/vm-<time>.png)
#        ./vm.sh shots [N] [SEC]   save N screenshots SEC seconds apart (default 20 x 2s), e.g. to catch the boot splash
#        ./vm.sh log               print the VM's serial console output
#        ./vm.sh stop
#        ./vm.sh install-test [fresh]
#                                  boot the installer ISO under UEFI with a blank 64 GB test disk (serial brasa-test-disk).
#                                  The default test ISO installs the plain desktop onto that disk by itself, then restarts
#                                  into it; BRASA_ISO=installer boots the normal ISO instead, and
#                                  BRASA_ISO=installer-test-encrypted installs with encryption (passphrase brasa-test-pass). "fresh" wipes the test disk
#                                  first. The disk lives in the Podman volume brasa-vm-disks (podman volume rm to remove).
# Env:   BRASA_VM_HOST             which configuration to boot: desktop (default, the plain desktop), blaze or forge
#        BRASA_VNC_PORT            host port for VNC (default 5900, localhost only)
#        BRASA_VM_KERNEL_PARAMS    extra kernel command line for this boot, e.g. plymouth.debug=stream:/dev/ttyS0
#        BRASA_VM_SCREENS          1 (default) or 2: a second screen (with a GPU only), shown on VNC port +1 (5901)
#        BRASA_VM_SCREEN           which screen `shot` and `shots` capture: 1 (default) or 2
#        BRASA_VM_GPU              auto (default): draw with this machine's GPU through a virtual GPU (virtio-gpu:
#                                  OpenGL via virgl, Vulkan via Venus), preferring an AMD card; none: software
#                                  rendering (the plain virtual VGA card); or a render node such as /dev/dri/renderD129
# With a GPU the VM renders on the real card, but it still cannot test HDR, VRR or real display output. It starts
# from a clean disk every time.
# Each start keeps only the current VM and garbage-collects the rest of the brasa-nix store (log: /tmp/gc.log
# in the container), so old multi-GB VM images don't pile up.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMAGE="${BRASA_NIX_IMAGE:-docker.io/nixos/nix:latest}"
NAME=brasa-vm
PORT="${BRASA_VNC_PORT:-5900}"
HOST="${BRASA_VM_HOST:-desktop}"
TOOLS='nix shell --inputs-from path:/work nixpkgs#socat nixpkgs#netpbm nixpkgs#gtk-vnc -c'
NIX_SETTINGS=$'experimental-features = nix-command flakes\nkeep-outputs = true\nkeep-derivations = true'

die() { echo "vm.sh: $*" >&2; exit 1; }
command -v podman >/dev/null || die "podman not found"
running() { podman container exists "$NAME" 2>/dev/null; }

# The render node the VM draws with: BRASA_VM_GPU, or the first AMD card (then any
# card) this user can open. Prints nothing for software rendering.
pick_gpu() {
    local want="${BRASA_VM_GPU:-auto}" node fallback=""
    case "$want" in
        none) return ;;
        /dev/*) [[ -r $want && -w $want ]] || die "can't open $want"; echo "$want"; return ;;
        auto) ;;
        *) die "BRASA_VM_GPU must be auto, none or a /dev/dri/renderD* path" ;;
    esac
    for node in /dev/dri/renderD*; do
        [[ -r $node && -w $node ]] || continue
        local driver
        driver=$(basename "$(readlink -f "/sys/class/drm/${node##*/}/device/driver")" 2>/dev/null || true)
        [[ $driver == amdgpu ]] && { echo "$node"; return; }
        [[ -z $fallback ]] && fallback=$node
    done
    echo "$fallback"
}

start() {
    running && die "already running (./vm.sh stop first, or ./vm.sh restart)"
    [[ -w /dev/kvm ]] || echo "warning: /dev/kvm not writable, the VM will be slow" >&2
    mkdir -p "$ROOT/.cache"
    local kvm=() gpu
    [[ -w /dev/kvm ]] && kvm=(--device /dev/kvm)
    gpu=$(pick_gpu)
    [[ -n $gpu ]] && kvm+=(--device "$gpu")
    if [[ -n $gpu ]]; then
        echo "GPU: $gpu ($(basename "$(readlink -f "/sys/class/drm/${gpu##*/}/device/driver")" 2>/dev/null || echo unknown driver)), through virtio-gpu"
    else
        echo "GPU: none, software rendering"
    fi
    podman run -d --rm --name "$NAME" "${kvm[@]}" \
        -v "$ROOT:/work" -w /work -v brasa-nix:/nix \
        -e "NIX_CONFIG=$NIX_SETTINGS" \
        -e "QEMU_KERNEL_PARAMS=${BRASA_VM_KERNEL_PARAMS:-}" \
        -e "BRASA_VM_HOST=$HOST" \
        -e "BRASA_VM_RENDER=$gpu" \
        -e "BRASA_VM_SCREENS=${BRASA_VM_SCREENS:-1}" \
        -p "127.0.0.1:$PORT:5900" -p "127.0.0.1:$((PORT + 1)):5901" "$IMAGE" sh -c '
set -e
# Root this VM (and the screenshot tools) so garbage collection keeps them...
vm=$(nix build "path:/work#nixosConfigurations.$BRASA_VM_HOST.config.system.build.vm" --out-link /nix/var/nix/gcroots/brasa-vm --print-out-paths)
nix build --inputs-from path:/work nixpkgs#socat nixpkgs#netpbm nixpkgs#gtk-vnc --out-link /nix/var/nix/gcroots/brasa-vm-tools
# The container runs its own tools (sh, nix, CA certificates) from this same store,
# linked from /bin, /usr/bin, /etc and /root/.nix-profile. Nix cannot see those links, so root each
# target, or garbage collection deletes them and the container stops working.
{ find /bin /usr/bin /etc -type l 2>/dev/null; echo /root/.nix-profile; echo /nix/var/nix/profiles/default; } | while read -r link; do
    target=$(readlink -f "$link") || continue
    case "$target" in /nix/store/*) ;; *) continue ;; esac
    path=${target#/nix/store/}; path=${path%%/*}
    ln -sfn "/nix/store/$path" "/nix/var/nix/gcroots/image-$path"
done
# ...then delete everything else unused, mainly the multi-GB store images of
# earlier VM builds. keep-outputs keeps the build inputs, so rebuilds stay fast.
display="-display vnc=0.0.0.0:0"
if [ -n "$BRASA_VM_RENDER" ]; then
    # QEMU draws for the guest with the real GPU, through Mesa from the same
    # nixpkgs, set up the way NixOS does it (/run/opengl-driver).
    mesa=$(nix build --inputs-from path:/work nixpkgs#mesa --out-link /nix/var/nix/gcroots/brasa-vm-mesa --print-out-paths)
    mkdir -p /run && ln -sfn "$mesa" /run/opengl-driver
    export __EGL_VENDOR_LIBRARY_FILENAMES="$mesa/share/glvnd/egl_vendor.d/50_mesa.json"
    export GBM_BACKENDS_PATH="$mesa/lib/gbm"
    export VK_ICD_FILENAMES=$(ls "$mesa"/share/vulkan/icd.d/radeon_icd.*.json "$mesa"/share/vulkan/icd.d/intel_icd.*.json 2>/dev/null | tr "\n" ":")
    # virtio-gpu: OpenGL through virgl, Vulkan through Venus (blob memory shared
    # with the host card). egl-headless renders offscreen; VNC shows the result.
    display="-vga none -device virtio-vga-gl,id=video0,max_outputs=$BRASA_VM_SCREENS,hostmem=4G,blob=true,venus=true -display egl-headless,rendernode=$BRASA_VM_RENDER -vnc 0.0.0.0:0,display=video0,head=0"
    # A second screen: the GPU'"'"'s second output, on its own VNC port.
    [ "$BRASA_VM_SCREENS" = 2 ] && display="$display -vnc 0.0.0.0:1,display=video0,head=1"
fi
(nix-collect-garbage > /tmp/gc.log 2>&1 &)
cd /tmp
QEMU_OPTS="$display -monitor unix:/tmp/mon,server,nowait -serial file:/tmp/serial.log" exec "$vm"/bin/run-brasa-*-vm
' >/dev/null
    echo "Building and booting (the first time takes a while)..."
    for _ in $(seq 1 300); do
        running || die "VM container exited; run ./nix.sh build 'path:.#nixosConfigurations.$HOST.config.system.build.vm' --no-link to see why"
        podman exec "$NAME" test -S /tmp/mon 2>/dev/null && { echo "VM is up. VNC: localhost:$PORT (no password)"; return; }
        sleep 5
    done
    die "timed out waiting for the VM"
}

install_test() {
    running && die "already running (./vm.sh stop first)"
    local kvm=()
    [[ -w /dev/kvm ]] && kvm=(--device /dev/kvm)
    [[ ${1:-} == fresh ]] && podman volume rm -f brasa-vm-disks >/dev/null 2>&1 || true
    mkdir -p "$ROOT/.cache"
    podman run -d --rm --name "$NAME" "${kvm[@]}" \
        -v "$ROOT:/work" -w /work -v brasa-nix:/nix -v brasa-vm-disks:/disks \
        -e "NIX_CONFIG=$NIX_SETTINGS" \
        -e "BRASA_ISO=${BRASA_ISO:-installer-test}" \
        -p "127.0.0.1:$PORT:5900" "$IMAGE" sh -c '
set -e
iso=$(nix build "path:/work#nixosConfigurations.$BRASA_ISO.config.system.build.isoImage" --out-link /nix/var/nix/gcroots/brasa-iso --print-out-paths)
qemu=$(nix build --inputs-from path:/work nixpkgs#qemu_kvm --out-link /nix/var/nix/gcroots/brasa-qemu --print-out-paths)
ovmf=$(nix build --inputs-from path:/work nixpkgs#OVMF.fd --out-link /nix/var/nix/gcroots/brasa-ovmf --print-out-paths)
nix build --inputs-from path:/work nixpkgs#socat nixpkgs#netpbm nixpkgs#gtk-vnc --out-link /nix/var/nix/gcroots/brasa-vm-tools
[ -f /disks/test.qcow2 ] || "$qemu"/bin/qemu-img create -f qcow2 /disks/test.qcow2 64G
[ -f /disks/vars.fd ] || install -m 644 "$ovmf"/FV/OVMF_VARS.fd /disks/vars.fd
accel=""; [ -e /dev/kvm ] && accel="-enable-kvm -cpu host"
cd /tmp
exec "$qemu"/bin/qemu-system-x86_64 $accel -machine q35 -m 4096 -smp 4 \
    -drive if=pflash,format=raw,readonly=on,file="$ovmf"/FV/OVMF_CODE.fd \
    -drive if=pflash,format=raw,file=/disks/vars.fd \
    -drive file=/disks/test.qcow2,if=none,id=d0,format=qcow2 -device virtio-blk-pci,drive=d0,serial=brasa-test-disk,bootindex=1 \
    -drive file="$(ls "$iso"/iso/*.iso)",media=cdrom,if=none,id=cd0,readonly=on -device ide-cd,drive=cd0,bootindex=2 \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
    -vga virtio -display vnc=0.0.0.0:0 -monitor unix:/tmp/mon,server,nowait -serial file:/tmp/serial.log
' >/dev/null
    echo "Building the installer ISO and booting it (the first time takes a while)..."
    for _ in $(seq 1 360); do
        running || die "VM container exited; run ./nix.sh build 'path:.#nixosConfigurations.installer.config.system.build.isoImage' --no-link to see why"
        podman exec "$NAME" test -S /tmp/mon 2>/dev/null && { echo "Installer VM is up. VNC: localhost:$PORT (no password)"; return; }
        sleep 5
    done
    die "timed out waiting for the installer VM"
}

shots() {
    running || die "not running (./vm.sh start)"
    local n="${1:-20}" sec="${2:-2}" dir="$ROOT/.cache/shots/$(date +%Y%m%d-%H%M%S)"
    mkdir -p "$dir"
    podman exec "$NAME" rm -rf /tmp/shots
    podman exec "$NAME" mkdir -p /tmp/shots
    local vnc=$(( ${BRASA_VM_SCREEN:-1} - 1 ))
    podman exec "$NAME" $TOOLS sh -c "
for i in \$(seq 1 $n); do
    f=\$(printf '%02d' \$i)
    [ $vnc = 0 ] && echo screendump /tmp/shots/\$f.ppm | socat - unix-connect:/tmp/mon >/dev/null
    sleep 0.3
    # With the GPU on, frames never pass through QEMU's own screen copy
    # (\"no surface\"): capture what VNC shows instead.
    if [ -s /tmp/shots/\$f.ppm ]; then
        pnmtopng /tmp/shots/\$f.ppm > /tmp/shots/\$f.png 2>/dev/null || true
    else
        gvnccapture localhost:$vnc /tmp/shots/\$f.png >/dev/null 2>&1 || true
    fi
    sleep $sec
done"
    podman cp "$NAME:/tmp/shots/." "$dir/"
    rm -f "$dir"/*.ppm
    echo "$dir"
}

case "${1:-}" in
    start) start ;;
    restart)
        running && podman stop -t 3 "$NAME" >/dev/null
        # The container removes itself after stopping; wait for that before starting.
        for _ in $(seq 1 30); do running || break; sleep 1; done
        start ;;
    stop) running && podman stop -t 3 "$NAME" >/dev/null && echo stopped || echo "not running" ;;
    shot)
        out="${2:-$ROOT/.cache/shots/vm-$(date +%Y%m%d-%H%M%S).png}"
        mkdir -p "$(dirname "$out")"
        d="$(shots 1 0)"; mv "$d/01.png" "$out"; rmdir "$d"; echo "$out" ;;
    shots) shots "${2:-20}" "${3:-2}" ;;
    install-test) install_test "${2:-}" ;;
    log) running || die "not running (./vm.sh start)"; podman exec "$NAME" cat /tmp/serial.log ;;
    *) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
