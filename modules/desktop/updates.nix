# Updates for an installed Brasa PC (Settings > Updates): it follows Brasa's
# releases.
#
# /etc/brasa is this PC's own small flake (the installer writes it): its
# settings (configuration.nix, hardware.nix) and one line naming the Brasa
# release it runs, `inputs.brasa.url = "github:OWNER/REPO/TAG";`. A release
# was built and tested on GitHub with the nixpkgs pinned in it, so the PC gets
# exactly that combination: Brasa's changes and NixOS's fixes together (a
# release comes with every change to Brasa and weekly for NixOS).
#
# brasa-update.service:
#   1. asks GitHub for the newest release (and saves its notes for Settings),
#   2. if it's newer, points the line at it and builds the new system for the
#      next restart.
# Nothing running changes, so an update can't break the session in use; the
# version before stays in the boot menu (hold Space at power-on). If anything
# fails, flake.nix and flake.lock are put back and nothing changes. With no
# binary cache yet, the build compiles Brasa's own programs on the PC.
#
# Progress is in /var/lib/brasa-update/status, which Settings reads: one line
# "state", then the time (seconds since 1970), then a message. States:
# checking, installing, current, restart, failed. The newest release's tag,
# title, notes and page are in /var/lib/brasa-update/latest.json.
# Administrators start an update without a password (polkit, below); anyone
# else is asked for one.
{ config, lib, pkgs, ... }:
let
  update = pkgs.writeShellScript "brasa-update" ''
    set -u
    src=/etc/brasa
    state=/var/lib/brasa-update
    mkdir -p "$state"
    say() { printf '%s\n%s\n%s\n' "$1" "$(date +%s)" "''${2:-}" > "$state/status.tmp" && mv "$state/status.tmp" "$state/status"; }
    restore() { cp "$state/flake.nix.before" "$src/flake.nix"; [ -f "$state/flake.lock.before" ] && cp "$state/flake.lock.before" "$src/flake.lock"; }

    # This PC's release: owner/repo/tag from its flake.
    pinned=$(sed -n 's|^ *inputs\.brasa\.url *= *"github:\([^"]*\)";.*|\1|p' "$src/flake.nix" 2>/dev/null | head -n1)
    if [ -z "$pinned" ]; then
      say failed "This computer wasn't installed with the Brasa installer, so it doesn't follow Brasa's releases."
      exit 1
    fi
    repo=''${pinned%/*}
    current=''${pinned##*/}

    say checking
    if ! json=$(curl -fsSL --max-time 30 -H 'Accept: application/vnd.github+json' "https://api.github.com/repos/$repo/releases/latest"); then
      say failed "Couldn't reach the update server. Check the internet connection and try again."
      exit 1
    fi
    latest=$(printf '%s' "$json" | jq -r '.tag_name // empty')
    if [ -z "$latest" ]; then
      say failed "The update server didn't say which version is newest. Try again later."
      exit 1
    fi
    printf '%s' "$json" | jq '{tag: .tag_name, title: .name, notes: .body, page: .html_url}' > "$state/latest.json.tmp" && mv "$state/latest.json.tmp" "$state/latest.json"
    if [ "$latest" = "$current" ]; then
      say current
      exit 0
    fi

    say installing "Brasa $latest"
    cp "$src/flake.nix" "$state/flake.nix.before"
    rm -f "$state/flake.lock.before"
    [ -f "$src/flake.lock" ] && cp "$src/flake.lock" "$state/flake.lock.before"
    sed -i "s|github:$repo/$current\"|github:$repo/$latest\"|" "$src/flake.nix"
    if nix flake lock --flake "path:$src" && nixos-rebuild boot --flake "path:$src#local"; then
      say restart "Restart to start Brasa $latest."
    else
      restore
      say failed "Brasa $latest couldn't be built, so nothing was changed. It will be tried again next time."
      exit 1
    fi
  '';
in
{
  systemd.services.brasa-update = {
    description = "Brasa update: the newest release, built for the next restart";
    path = [ config.nix.package config.system.build.nixos-rebuild pkgs.git pkgs.coreutils pkgs.gnused pkgs.curl pkgs.jq ];
    serviceConfig = {
      Type = "oneshot";
      ExecStart = update;
      # Building is heavy; keep the desktop smooth while it runs.
      Nice = 19;
      IOSchedulingClass = "idle";
    };
  };
  systemd.tmpfiles.rules = [ "d /var/lib/brasa-update 0755 root root -" ];

  # Administrators (wheel) may start an update without a password.
  security.polkit.extraConfig = ''
    polkit.addRule(function(action, subject) {
      if (action.id == "org.freedesktop.systemd1.manage-units" &&
          action.lookup("unit") == "brasa-update.service" &&
          action.lookup("verb") == "start" &&
          subject.isInGroup("wheel") && subject.local && subject.active) {
        return polkit.Result.YES;
      }
    });
  '';
}
