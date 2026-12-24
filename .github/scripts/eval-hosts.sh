#!/usr/bin/env bash
# Evaluate every host's system derivation without building it, then check
# the generated Hyprland config of each host that has one with its Hyprland
# (verify-hyprland.sh: the flake check hyprland-<host>, which builds only the
# config files and fetches Hyprland).
# Writes the output per host to eval-<host>.log and fails if any host fails.
# Evaluation warnings do not fail the script; they are reported as the
# `warnings` step output when run in GitHub Actions. In any CI (CI=true, as
# GitHub Actions and Tangled set it) every host's log is printed.
#
# Locally, a passing result is remembered per working-copy tree in
# .eval-checked (gitignored), so the same contents are not evaluated twice.
# Pass --force to evaluate anyway.
set -uo pipefail

status=0
ci=${CI:-}
gha=${GITHUB_ACTIONS:-}
cache=.eval-checked
force=false
[ "${1:-}" = --force ] && force=true

# Fingerprint of the working copy's contents; unaffected by commit messages
tree=""
if [ -z "$ci" ] && commit=$(jj log -r @ --no-graph -T commit_id 2>/dev/null); then
  tree=$(git rev-parse "$commit^{tree}" 2>/dev/null) || tree=""
fi

if [ -n "$tree" ] && [ "$force" = false ] && hit=$(grep -m 1 "^$tree " "$cache" 2>/dev/null); then
  echo "already checked: these contents evaluate (${tree:0:12})"
  [ "${hit#* }" = true ] && echo "note: that check had evaluation warnings; use --force to see them"
  exit 0
fi

if ! hosts=$(nix eval --raw .#nixosConfigurations --apply 'c: toString (builtins.attrNames c)'); then
  echo "could not list the hosts"
  exit 1
fi

# Locally quiet; in CI streamed with timings, since fetching Hyprland and
# building the config can take a while
verify_hyprland() {
  if [ -z "$ci" ]; then
    .github/scripts/verify-hyprland.sh "$1" >"hyprland-$1.log" 2>&1
    return
  fi
  echo "$1: checking the Hyprland config (${SECONDS}s in)"
  .github/scripts/verify-hyprland.sh "$1" 2>&1 | tee "hyprland-$1.log"
  local s=${PIPESTATUS[0]}
  echo "$1: Hyprland check done (${SECONDS}s in)"
  return "$s"
}

for host in $hosts; do
  [ -n "$gha" ] && echo "::group::Evaluate $host"
  if nix eval --raw ".#nixosConfigurations.$host.config.system.build.toplevel.drvPath" \
    >"eval-$host.log" 2>&1; then
    echo "$host: ok${ci:+ (${SECONDS}s in)}"
    # Locally the log is only interesting when something is wrong
    [ -n "$ci" ] && cat "eval-$host.log" && echo
    if [ "$(nix eval ".#nixosConfigurations.$host.config.programs.hyprland.enable" 2>/dev/null)" = true ] &&
      ! verify_hyprland "$host"; then
      echo "$host: Hyprland config FAILED"
      status=1
      # Into the eval log too, which is what gets handed on to fix things
      if [ -n "$ci" ]; then
        cat "hyprland-$host.log" >>"eval-$host.log"
      else
        tee -a "eval-$host.log" <"hyprland-$host.log"
      fi
      echo
    fi
  else
    echo "$host: FAILED"
    status=1
    cat "eval-$host.log"
    echo
  fi
  [ -n "$gha" ] && echo "::endgroup::"
done

warnings=false
if grep -E '^(evaluation warning|trace: (evaluation )?warning):' eval-*.log; then
  warnings=true
  echo "Evaluation warnings found"
fi
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  echo "warnings=$warnings" >>"$GITHUB_OUTPUT"
fi

if [ "$status" -eq 0 ] && [ -n "$tree" ]; then
  # Keep the most recent 50 passing trees
  { echo "$tree $warnings"; grep -v "^$tree " "$cache" 2>/dev/null | head -n 49; } >"$cache.tmp"
  mv "$cache.tmp" "$cache"
fi

exit "$status"
