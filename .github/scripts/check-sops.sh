#!/usr/bin/env bash
# Check .sops.yaml is what the flake generates (.#sops.config), and that every
# file in its recipients (modules/den/aspects/core/secrets.nix) is encrypted
# to exactly its listed keys.
# Offline; needs no key. Fix with `just sops-config` and `sops updatekeys`.
set -euo pipefail
cd "$(dirname "$0")/../.."
status=0

if ! diff -q <(nix eval --raw .#sops.config 2>/dev/null) .sops.yaml >/dev/null; then
  echo ".sops.yaml is out of date with the recipients in modules/den/aspects/core/secrets.nix: run \`just sops-config\`"
  status=1
fi

# One "file<TAB>sorted keys" line per file in the recipients
# shellcheck disable=SC2016 # ${...} is Nix interpolation
listed='
  files: builtins.concatStringsSep "" (map (f:
    "${f}\t${builtins.concatStringsSep " " (builtins.sort builtins.lessThan files.${f})}\n"
  ) (builtins.attrNames files))'

while IFS=$'\t' read -r file want; do
  if [ ! -e "$file" ]; then
    echo "$file has recipients but is missing"
    status=1
    continue
  fi
  have=$(sed -nE 's/^ *recipient: (.*)$/\1/p' "$file" | sort | paste -sd ' ')
  if [ "$have" != "$want" ]; then
    echo "$file is not encrypted to its recipients: run \`sops updatekeys $file\`"
    status=1
  fi
done < <(nix eval --raw .#sops.recipients --apply "$listed" 2>/dev/null)

[ "$status" -eq 0 ] && echo "sops: .sops.yaml and secrets/ match their recipients"
exit "$status"
