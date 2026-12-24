#!/usr/bin/env bash
# Check a host's generated Hyprland config with that host's Hyprland
# (`Hyprland --verify-config`), so a Hyprland update that renames or removes
# something the Lua config uses is caught before switching. Builds the flake
# check hyprland-<host> (modules/den/aspects/graphical/hyprland/default.nix),
# which `nix flake check` runs too. Usage: verify-hyprland.sh <host>
#
# Exit 0: config ok. 1: config errors (printed). Anything else: the check
# itself could not run.
set -uo pipefail

host=${1:?usage: verify-hyprland.sh <host>}
check=".#checks.x86_64-linux.hyprland-$host"

# The check's output (and on failure its errors) goes to stderr as it builds
if nix build --no-link -L "$check" >&2; then
  echo "$host: Hyprland config ok"
  exit 0
fi
if nix log "$check" 2>/dev/null | grep -q "Hyprland config has errors"; then
  exit 1
fi
echo "$host: the Hyprland config check did not run"
exit 2
