# List the available recipes
default:
    @just --list

# Evaluate both hosts and check their Hyprland configs (same check as CI); the evaluation is skipped if these contents already passed, unless --force
check *args:
    @.github/scripts/checks.py --validate
    @.github/scripts/check-sops.sh
    @just check-flake-file
    .github/scripts/eval-hosts.sh {{ args }}

# Regenerate flake.nix from the modules' flake-file.inputs (flake-file)
write-flake:
    nix run .#write-flake

# Update inputs (all, or those named) as their own jj change with flake.nix regenerated, check it, and start a new change on top
update *inputs:
    jj new -m "flake.lock: update{{ if inputs == '' { '' } else { ' ' + inputs } }}"
    @# Drop an empty, undescribed change left below it, e.g. by the last update
    jj abandon '@- & empty() & description(exact:"") ~ bookmarks() ~ root()'
    nix flake update {{ inputs }}
    jj new
    nix run .#write-flake
    jj squash
    @# Nothing was updated: drop the empty update change; otherwise check it
    @if [ -n "$(jj log --no-graph -r '@- & empty()' -T '"x"')" ]; then jj abandon @-; echo "Nothing to update"; else just check; fi

# Fail when flake.nix is stale (run `just write-flake`)
check-flake-file:
    @nix build --no-link .#checks.x86_64-linux.check-flake-file || { echo "flake.nix is stale: run 'just write-flake'"; exit 1; }
    @echo "flake.nix matches the modules' flake-file inputs"

# Check, then push (jj does not run git hooks, so use this instead of `jj git push`)
push *args: check
    jj git push {{ args }}

# Link the Home Manager-generated .luarc.json into the repo for Hyprland Lua completions
luarc:
    ln -sfn ~/.config/hypr/.luarc.json .luarc.json

# Build and switch this host
switch:
    nh os switch

# Build and switch, offloading builds to the remote builders in /etc/nix/machines
switch-remote:
    nh os switch --builders "@/etc/nix/machines"

# Regenerate .sops.yaml from the recipients in modules/den/aspects/core/secrets.nix
sops-config:
    nix eval --raw .#sops.config > .sops.yaml

alias sw := switch
alias swr := switch-remote

# Report which ##CHECK: markers in the repo are true (see .github/scripts/checks.py)
checks *args:
    @.github/scripts/checks.py {{ args }}

# Check recipes ([group('check')]) are the functions of ##CHECK: markers.
# Exit 0 true, 1 false, else unknown. stdout reaches Claude in the update
# workflow: only own wording and identifiers there, never fetched free text
# (PR titles, commit messages, API errors); those go to stderr.
# See .github/scripts/checks.py.

# Check: nixpkgs PR has reached the nixos-unstable branch
[group('check')]
nixpkgs_unstable pr:
    @.github/scripts/check-nixpkgs.py branch nixos-unstable {{ pr }}

# Check: nixpkgs PR is in the nixpkgs revision pinned in flake.lock
[group('check')]
nixpkgs_locked pr:
    @.github/scripts/check-nixpkgs.py locked {{ pr }}

# Check: the locked nixpkgs has a package at an attribute path (e.g. kdePackages.mpvqt)
[group('check')]
nixpkgs_has attr:
    @.github/scripts/check-nixpkgs-has.py {{ quote(attr) }}

# Check: the linux-firmware in the locked nixpkgs ships a file (path under /lib/firmware)
[group('check')]
linux_firmware_has path:
    @.github/scripts/check-linux-firmware.py {{ quote(path) }}

# Check: GitHub issue (owner/repo, number) is closed as completed
[group('check')]
github_issue_closed repo number:
    @.github/scripts/check-github-issue.py {{ quote(repo) }} {{ quote(number) }}

# Check: GitHub repo (owner/repo) has a latest release other than tag
[group('check')]
github_release_newer repo tag:
    @.github/scripts/check-github-release.py {{ quote(repo) }} {{ quote(tag) }}
