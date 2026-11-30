#!/usr/bin/env bash
# Check .sops.yaml is what secrets/sops-config.nix generates, and that every
# file in secrets/recipients.nix is encrypted to exactly its listed keys.
# Offline; needs no key. Fix with `just sops-config` and `sops updatekeys`.
set -euo pipefail
cd "$(dirname "$0")/../.."
status=0

if ! diff -q <(nix eval --raw -f secrets/sops-config.nix) .sops.yaml >/dev/null; then
  echo ".sops.yaml is out of date with secrets/recipients.nix: run \`just sops-config\`"
  status=1
fi

# One "file<TAB>sorted keys" line per file in secrets/recipients.nix
# shellcheck disable=SC2016 # ${...} is Nix interpolation
listed='
  let files = import ./secrets/recipients.nix; in
  builtins.concatStringsSep "" (map (f:
    "${f}\t${builtins.concatStringsSep " " (builtins.sort builtins.lessThan files.${f})}\n"
  ) (builtins.attrNames files))'

while IFS=$'\t' read -r file want; do
  if [ ! -e "$file" ]; then
    echo "$file is listed in secrets/recipients.nix but missing"
    status=1
    continue
  fi
  have=$(sed -nE 's/^ *recipient: (.*)$/\1/p' "$file" | sort | paste -sd ' ')
  if [ "$have" != "$want" ]; then
    echo "$file is not encrypted to the keys in secrets/recipients.nix: run \`sops updatekeys $file\`"
    status=1
  fi
done < <(nix eval --raw --impure --expr "$listed")

[ "$status" -eq 0 ] && echo "sops: .sops.yaml and secrets/ match secrets/recipients.nix"
exit "$status"
