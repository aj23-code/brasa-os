# Updates for an installed Brasa PC (Settings > Updates).
#
# The system is built from the Brasa source in /etc/brasa (the installer puts
# it there; hosts/local is this PC). brasa-update.service:
#   1. updates the pinned sources (flake.lock: nixpkgs, so every app, driver
#      and the kernel),
#   2. builds the new system and makes it the one the next restart starts.
# Nothing running changes, so an update can't break the session in use; the
# version before stays in the boot menu (hold Space at power-on) to go back
# to. If anything fails, flake.lock is put back and nothing changes.
#
# Brasa's own code (the compositor, shell, Settings) is updated along with it
# once Brasa has a place to publish from; until then /etc/brasa keeps the
# Brasa it was installed with.
#
# Progress is in /var/lib/brasa-update/status, which Settings reads: one line
# "state", then the time (seconds since 1970), then a message. States:
# checking, installing, current, restart, failed. Administrators start an
# update without a password (polkit, below); anyone else is asked for one.
{ config, lib, pkgs, ... }:
let
  update = pkgs.writeShellScript "brasa-update" ''
    set -u
    src=/etc/brasa
    state=/var/lib/brasa-update
    mkdir -p "$state"
    say() { printf '%s\n%s\n%s\n' "$1" "$(date +%s)" "''${2:-}" > "$state/status.tmp" && mv "$state/status.tmp" "$state/status"; }

    if [ ! -d "$src/hosts/local" ]; then
      say failed "This computer wasn't installed by the Brasa installer, so it has no source to update from."
      exit 1
    fi
    say checking
    cp "$src/flake.lock" "$state/flake.lock.before"
    if ! nix flake update --flake "path:$src"; then
      cp "$state/flake.lock.before" "$src/flake.lock"
      say failed "Couldn't reach the update servers. Check the internet connection and try again."
      exit 1
    fi
    if cmp -s "$src/flake.lock" "$state/flake.lock.before"; then
      say current
      exit 0
    fi
    say installing
    if nixos-rebuild boot --flake "path:$src#local"; then
      say restart "Restart to start the new version."
    else
      cp "$state/flake.lock.before" "$src/flake.lock"
      say failed "The update couldn't be built, so nothing was changed. It will be tried again next time."
      exit 1
    fi
  '';
in
{
  systemd.services.brasa-update = {
    description = "Brasa update: new sources, built for the next restart";
    path = [ config.nix.package config.system.build.nixos-rebuild pkgs.git pkgs.coreutils pkgs.diffutils ];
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
