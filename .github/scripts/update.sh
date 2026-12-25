#!/usr/bin/env bash
# The weekly flake update, for any CI (.tangled/workflows/update.yml): update
# flake.lock, have Claude fix evaluation errors and act on ##CHECK markers
# that became true, then push the update branch and open or update its pull
# request on Tangled. The same steps as .github/workflows/update-flake.yml.
#
# usage: update.sh [--dry-run] [--no-claude]
#   --dry-run    don't push or touch the pull request; print its body instead.
#                Required outside CI (CI unset), where the script works in a
#                temporary clone of HEAD, so your checkout is left alone.
#   --no-claude  skip the Claude steps
#
# Environment (all optional):
#   BRANCH BASE              update branch and its target (update-flake-lock, main)
#   PUSH_URL                 where BOT_SSH_KEY pushes (git@tangled.org:lindh.dev/nix)
#   CLAUDE_CODE_OAUTH_TOKEN  enables the Claude steps in CI
#   GH_TOKEN                 for the check recipes (gh api)
#   BOT_HANDLE BOT_APP_PASSWORD
#                            push (over HTTPS) and open the pull request as
#                            the bot. Never in Claude's environment.
#   BOT_SSH_KEY              push over SSH with this key instead
#   DEADLINE                 seconds the whole run may take (840, under the
#                            hosted spindle's 15-minute workflow limit);
#                            Claude gets what is left after RESERVE (150) for
#                            the steps after it. Only that limit needs it: on
#                            a spindle without one (nas), set it high in
#                            .tangled/workflows/update.yml
set -uo pipefail

dry_run=false
use_claude=true
for arg; do
  case $arg in
  --dry-run) dry_run=true ;;
  --no-claude) use_claude=false ;;
  *)
    echo "usage: update.sh [--dry-run] [--no-claude]" >&2
    exit 2
    ;;
  esac
done

BRANCH=${BRANCH:-update-flake-lock}
BASE=${BASE:-main}
PUSH_URL=${PUSH_URL:-git@tangled.org:lindh.dev/nix}
DEADLINE=${DEADLINE:-840}
RESERVE=${RESERVE:-150}
here=$(dirname "$(readlink -f "$0")")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Evaluated before and after the update for the pull request's summary.
# Keep in sync with .github/workflows/update-flake.yml and refresh-pr.yml
VERSIONS_EXPR='c: {
  "kernel (desktop)" = c.desktop.config.boot.kernelPackages.kernel.version;
  "kernel (xps)" = c.xps.config.boot.kernelPackages.kernel.version;
  "hyprland" = c.desktop.config.programs.hyprland.package.version;
  "mesa" = c.desktop.pkgs.mesa.version;
  "nvidia (xps)" = c.xps.config.hardware.nvidia.package.version;
  "nixpkgs" = c.desktop.config.system.nixos.version;
}'

if [ -z "${CI:-}" ]; then
  if [ "$dry_run" = false ]; then
    echo "outside CI only --dry-run is allowed (it works in a temporary clone)" >&2
    exit 2
  fi
  git clone -q "$here/../.." "$tmp/repo" || exit 2
  echo "dry run in a clone of HEAD ($(git -C "$tmp/repo" rev-parse --short HEAD))"
  cd "$tmp/repo" || exit 2
else
  cd "$here/../.." || exit 2
fi
start=$(git rev-parse HEAD)
# jq is used here and by pr-body.sh; CI has it, a desktop might not
if ! command -v jq >/dev/null; then
  PATH=$(nix build --no-link --print-out-paths --inputs-from . nixpkgs#jq.bin)/bin:$PATH || exit 2
fi
# Commits by this script are never signed (no key in CI, and no prompt locally)
commit() { git -c commit.gpgsign=false commit -q "$@"; }
evaluate() {
  .github/scripts/eval-hosts.sh
  local s=$?
  warnings=false
  grep -qE '^(evaluation warning|trace: (evaluation )?warning):' eval-*.log 2>/dev/null && warnings=true
  return "$s"
}

claude=()
if [ "$use_claude" = true ]; then
  if [ -n "${CI:-}" ] && [ -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" ]; then
    echo "no CLAUDE_CODE_OAUTH_TOKEN: skipping the Claude steps"
  elif command -v claude >/dev/null; then
    claude=(claude)
  else
    # Fetched when first needed, in ensure_claude
    claude=(nixpkgs#claude-code)
  fi
fi
ensure_claude() {
  [ "${claude[0]}" = nixpkgs#claude-code ] || return 0
  # Unfree, so not in cache.nixos.org: the first run downloads and patches it
  local out
  out=$(NIXPKGS_ALLOW_UNFREE=1 nix build --impure --no-link --print-out-paths --inputs-from . nixpkgs#claude-code) || return 1
  claude=("$out/bin/claude")
}
notes=()
# run_claude <prompt file> <allowed tools> <what it does, for the PR body>:
# within the time left, which the prompt is told, and without the bot's
# credentials or the GitHub token in its environment. If the time runs out,
# its changes are discarded rather than committed half done.
run_claude() {
  ensure_claude || {
    notes+=("Claude could not be installed, so it did not $3.")
    return 1
  }
  # Counted after the download above, so it doesn't eat into Claude's time
  local budget=$((DEADLINE - SECONDS - RESERVE))
  if [ "$budget" -lt 120 ]; then
    echo "only ${budget}s left: skipping Claude"
    notes+=("There was no time left for Claude to $3.")
    return 1
  fi
  echo "Claude: $(basename "$1"), up to ${budget}s"
  local prompt status
  prompt="$(cat "$1")

You have about $((budget / 60)) minutes for this; after that you are stopped
and your changes are discarded. If you can't finish in time, stop early:
undo what you can't complete, keep what works, and explain in your summary."
  env -u BOT_APP_PASSWORD -u BOT_SSH_KEY -u TANGLED_PASSWORD -u GH_TOKEN \
    timeout --kill-after=15 "$budget" "${claude[@]}" -p "$prompt" \
    --max-turns 60 --add-dir /nix/store --allowedTools "$2"
  status=$?
  if [ "$status" -eq 124 ] || [ "$status" -eq 137 ]; then
    echo "Claude ran out of time: discarding its changes"
    # Tracked files back to HEAD and untracked ones removed; ignored files
    # (eval logs, summaries, Nix's cache) stay
    git checkout -q -- . && git clean -fdq
    notes+=("Claude ran out of time trying to $3; its changes were discarded.")
    return 1
  fi
}
tools='Read,Edit,Write,Glob,Grep,Bash(.github/scripts/eval-hosts.sh:*),Bash(./.github/scripts/eval-hosts.sh:*),Bash(bash .github/scripts/eval-hosts.sh:*),Bash(nix eval:*),Bash(git diff:*),Bash(git status:*),Bash(cat:*),Bash(head:*),Bash(tail:*),Bash(grep:*),Bash(ls:*)'

echo "== versions before"
nix eval --json .#nixosConfigurations --apply "$VERSIONS_EXPR" >"$tmp/before.json" || echo '{}' >"$tmp/before.json"

# flake.nix is generated (flake-file); a new flake-file can render it
# differently, so regenerate it after updating
echo "== update flake.lock"
cp flake.lock "$tmp/base.lock"
nix flake update
nix run .#write-flake
if git diff --quiet -- flake.lock flake.nix; then changed=false; else changed=true; fi
# The input changes for the pull request, from the lock files rather than
# the update's output (which has git's fetch progress in it)
.github/scripts/lock-diff.py "$tmp/base.lock" flake.lock >"$tmp/inputs.txt"

# ##CHECK: markers, after the update so checks against flake.lock see the new
# revision. checks-todo.md holds only text this repo controls: file, line,
# expression, instructions, and the recipes' stdout (which by convention
# carries no fetched free text, see checks.py). Never add stderr to it.
echo "== evaluate ##CHECK markers"
.github/scripts/checks.py --json >"$tmp/checks.json"
checks_status=$?
[ "$checks_status" -eq 0 ] && checks=success || checks=failure
jq -r '.[] | select(.result == "true")
       | "## \(.file):\(.line)\n\nCheck: `\(.expr)`\n\n"
         + ([.calls[] | select(.stdout != "")
             | "- `\(.call)` = \(.result): " + (.stdout | gsub("\n"; "\n  "))]
            | if length > 0 then "Check output:\n" + join("\n") + "\n\n" else "" end)
         + (if .instructions == "" then "(No instructions: infer the fix from the code around the marker.)"
            else .instructions end) + "\n"' \
  "$tmp/checks.json" >checks-todo.md 2>/dev/null
jq -r '.[] | "\(.error // .result)\t\(.file):\(.line)\t\(.expr)"' "$tmp/checks.json" 2>/dev/null
[ -s checks-todo.md ] && todo=true || todo=false

# A pull request is for a lock update, or for true markers Claude can act on
if [ "$changed" = false ] && { [ "$todo" = false ] || [ ${#claude[@]} -eq 0 ]; }; then
  echo "flake.lock is unchanged and there are no markers to act on: nothing to do"
  exit 0
fi

git checkout -q -B "$BRANCH"
[ "$changed" = true ] && commit -m "flake.lock: update" -- flake.lock flake.nix

echo "== evaluate hosts"
evaluate
eval_status=$?
fixed=false resolved=false

if { [ "$eval_status" -ne 0 ] || [ "$warnings" = true ]; } && [ ${#claude[@]} -gt 0 ]; then
  echo "== fix evaluation with Claude"
  run_claude "$here/prompts/fix-eval.md" "$tools" "fix the evaluation"
  git checkout -q -- flake.lock flake.nix .github
  # Scratch files (eval-*.log, claude-*.md) are gitignored
  git add -A -- . ':!.github'
  if ! git diff --cached --quiet; then
    commit -m "fix evaluation errors and warnings after flake update"
    fixed=true
  fi
fi

if [ "$todo" = true ] && [ ${#claude[@]} -gt 0 ]; then
  echo "== resolve true ##CHECK markers with Claude"
  run_claude "$here/prompts/resolve-checks.md" "$tools,Bash(.github/scripts/checks.py --validate)" \
    "act on the true ##CHECK markers"
  git checkout -q -- flake.lock flake.nix .github
  # Regenerate flake.nix without inputs Claude removed, then drop their lock
  # entries; without --update-input this updates nothing
  nix run .#write-flake
  nix flake lock
  git add -A -- . ':!.github'
  if ! git diff --cached --quiet; then
    commit -m "resolve passing ##CHECK markers"
    resolved=true
  fi
fi

if [ "$fixed" = true ] || [ "$resolved" = true ]; then
  echo "== evaluate hosts again"
  evaluate
  eval_status=$?
fi
[ "$eval_status" -eq 0 ] && eval=success || eval=failure

echo "== versions after"
nix eval --json .#nixosConfigurations --apply "$VERSIONS_EXPR" >"$tmp/after.json" || echo '{}' >"$tmp/after.json"

if [ "$changed" = true ]; then
  intro="Automated weekly \`nix flake update\`."
  title="flake.lock: update"
else
  intro="Automated weekly run. \`flake.lock\` is unchanged; this pull request is for \`##CHECK:\` markers that became true."
  title="Resolve passing ##CHECK markers"
fi
ok=$(INTRO=$intro NOTE="${notes[*]}" EVAL=$eval WARNINGS=$warnings FIXED=$fixed RESOLVED=$resolved CHECKS=$checks \
  BEFORE="$tmp/before.json" AFTER="$tmp/after.json" INPUTS="$tmp/inputs.txt" \
  CHECKS_JSON="$tmp/checks.json" .github/scripts/pr-body.sh "$tmp/body.md" | sed -n 's/^ok=//p')
# Tangled has no draft pull requests: say it in the title instead
[ "$ok" = true ] || title="[evaluation fails] $title"

if [ "$(git rev-parse HEAD)" = "$start" ]; then
  echo "no commits: nothing to push"
  exit 0
fi

if [ "$dry_run" = true ]; then
  echo "== dry run: would push $BRANCH and open or update the pull request"
  echo "title: $title"
  git log --oneline "$start..HEAD"
  echo
  cat "$tmp/body.md"
else
  # The bot's session also pushes: `tangled auth setup-git` makes the CLI
  # git's credential helper, which gets a short-lived token per push
  ##CHECK: nixpkgs_locked(604155)
  ## Use the locked nixpkgs' package: `--inputs-from . nixpkgs#tangled-cli`
  ## instead of the nixpkgs commit pinned below.
  # tangled#cli (the flake input) would be compiled here, too slow for the
  # hosted spindle's time limit; this nixpkgs commit's build is cached
  TANGLED=$(nix build --no-link --print-out-paths \
    github:NixOS/nixpkgs/43d237b34cd19a93d9b9a92f83dfc63f76298cca#tangled-cli)/bin/tangled || exit 1
  export TANGLED PATH="${TANGLED%/*}:$PATH" # the credential helper runs `tangled`
  TANGLED_PASSWORD=${BOT_APP_PASSWORD:?BOT_APP_PASSWORD is needed to push} \
    "$TANGLED" auth login "${BOT_HANDLE:?BOT_HANDLE is needed to push}" || exit 1

  echo "== push $BRANCH"
  if [ -n "${BOT_SSH_KEY:-}" ]; then
    printf '%s\n' "$BOT_SSH_KEY" >"$tmp/key"
    chmod 600 "$tmp/key"
    export GIT_SSH_COMMAND="ssh -i $tmp/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$here/tangled_known_hosts"
  else
    # The helper is set for the knot's host, which origin points to: the
    # spindle clones from the knot's HTTPS URL
    "$TANGLED" auth setup-git || exit 1
    PUSH_URL=origin
  fi
  # skip-ci: this run is the check, and the pull request says how it went.
  # Without it if the server takes no push options
  if ! git push --force -o skip-ci "$PUSH_URL" "$BRANCH" 2>"$tmp/push.err"; then
    cat "$tmp/push.err" >&2
    grep -qi "push options" "$tmp/push.err" || exit 1
    git push --force "$PUSH_URL" "$BRANCH" || exit 1
  fi

  echo "== pull request"
  "$here/tangled-pr.sh" "$BRANCH" "$BASE" "$title" "$tmp/body.md" || exit 1
fi

# Fail the run when the update doesn't evaluate, so it shows as failed
[ "$ok" = true ]
