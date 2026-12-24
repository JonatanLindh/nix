#!/usr/bin/env bash
# Check .sops.yaml is what the flake generates (.#sops.config), and that every
# file in its recipients (modules/den/aspects/core/secrets.nix) is encrypted
# to exactly its listed keys. Builds the flake check sops, defined there,
# which `nix flake check` runs too.
# Offline; needs no key. Fix with `just sops-config` and `sops updatekeys`.
set -uo pipefail
cd "$(dirname "$0")/../.." || exit 2

if out=$(nix build --no-link -L .#checks.x86_64-linux.sops 2>&1); then
  echo "sops: .sops.yaml and secrets/ match their recipients"
  exit 0
fi
# The check's own messages, else Nix's error
msgs=$(sed -n 's/^check-sops> //p' <<<"$out")
echo "${msgs:-$out}"
exit 1
