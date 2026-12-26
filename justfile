# List the available recipes
default:
    @just --list

# Evaluate both hosts and check their Hyprland configs (same check as CI); the evaluation is skipped if these contents already passed, unless --force
check *args:
    @ci/checks.py --validate
    @ci/check-sops.sh
    @just check-flake-file
    ci/eval-hosts.sh {{ args }}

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

# Build a host here and switch it over SSH (`ssh <host>`), asking for its sudo password
deploy host *args:
    nh os switch . --hostname {{ host }} --target-host {{ host }} {{ args }}

# Regenerate .sops.yaml from the recipients in modules/den/aspects/core/secrets.nix
sops-config:
    nix eval --raw .#sops.config > .sops.yaml

# Copy Sonarr's, Radarr's, Prowlarr's and Jackett's API keys into secrets/arr.yaml (services/arr); a new key for one that has none yet
arr-keys-import:
    #!/usr/bin/env bash
    set -euo pipefail
    import() {
        local name=$1 key=$2
        [ -n "$key" ] || { key=$(python3 -c 'import secrets; print(secrets.token_hex(16))'); echo "$name: no key yet, made a new one"; }
        sops set secrets/arr.yaml "[\"$name-api-key\"]" "\"$key\""
        echo "$name-api-key set"
    }
    for app in sonarr:/var/lib/sonarr/.config/NzbDrone radarr:/var/lib/radarr/.config/Radarr prowlarr:/var/lib/private/prowlarr; do
        import "${app%%:*}" "$(sudo sed -n 's|.*<ApiKey>\(.*\)</ApiKey>.*|\1|p' "${app#*:}/config.xml" 2>/dev/null || true)"
    done
    import jackett "$(sudo python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1])).get("APIKey") or "")' /var/lib/jackett/.config/Jackett/ServerConfig.json 2>/dev/null || true)"

# Put Seerr's API key (in Seerr: Settings → General) into secrets/arr.yaml, for the requests on the status pages (services/status)
seerr-key-set:
    #!/usr/bin/env bash
    set -euo pipefail
    read -rsp "Seerr's API key: " key && echo
    [ -n "$key" ] || { echo "nothing entered, nothing changed"; exit 1; }
    sops set secrets/arr.yaml '["seerr-api-key"]' "$(python3 -c 'import json, sys; print(json.dumps(sys.stdin.read().strip()))' <<< "$key")"
    echo "seerr-api-key set"

# Write Jackett's indexers into secrets/arr.yaml's jackett-indexers (services/arr); none ({}) before Jackett has any
arr-jackett-export:
    #!/usr/bin/env bash
    set -euo pipefail
    indexers=$(sudo python3 -I -c 'import json, pathlib, sys; d = pathlib.Path(sys.argv[1]); print(json.dumps({p.stem: json.loads(p.read_text()) for p in sorted(d.glob("*.json"))} if d.is_dir() else {}))' /var/lib/jackett/.config/Jackett/Indexers)
    sops set secrets/arr.yaml '["jackett-indexers"]' "$(python3 -c 'import json, sys; print(json.dumps(sys.stdin.read()))' <<< "$indexers")"
    echo "jackett-indexers set: $(python3 -c 'import json, sys; print(", ".join(json.load(sys.stdin)) or "none")' <<< "$indexers")"

# Write Prowlarr's indexers into secrets/arr.yaml's prowlarr-indexers (services/arr), as OpenTofu reads them
arr-indexers-export:
    #!/usr/bin/env bash
    set -euo pipefail
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    key=$(sudo sed -n 's|.*<ApiKey>\(.*\)</ApiKey>.*|\1|p' /var/lib/private/prowlarr/config.xml)
    for path in indexer tag; do
        curl -sf -H "X-Api-Key: $key" "http://localhost:9696/api/v1/$path" > "$tmp/$path.json"
    done
    python3 -I modules/den/aspects/services/arr/indexers-export.py "$tmp/indexer.json" "$tmp/tag.json" > "$tmp/indexers.json"
    sops set secrets/arr.yaml '["prowlarr-indexers"]' "$(python3 -c 'import json, sys; print(json.dumps(sys.stdin.read()))' < "$tmp/indexers.json")"
    echo "prowlarr-indexers set: $(python3 -c 'import json, sys; print(", ".join(i["name"] for i in json.load(sys.stdin)))' < "$tmp/indexers.json")"

alias sw := switch
alias swr := switch-remote

# Report which ##CHECK: markers in the repo are true (see ci/checks.py)
checks *args:
    @ci/checks.py {{ args }}

# Check recipes ([group('check')]) are the functions of ##CHECK: markers.
# Exit 0 true, 1 false, else unknown. stdout reaches Claude in the update
# workflow: only own wording and identifiers there, never fetched free text
# (PR titles, commit messages, API errors); those go to stderr.
# See ci/checks.py.

# Check: nixpkgs PR has reached the nixos-unstable branch
[group('check')]
nixpkgs_unstable pr:
    @ci/check-nixpkgs.py branch nixos-unstable {{ pr }}

# Check: nixpkgs PR is in the nixpkgs revision pinned in flake.lock
[group('check')]
nixpkgs_locked pr:
    @ci/check-nixpkgs.py locked {{ pr }}

# Check: the locked nixpkgs has a package at an attribute path (e.g. kdePackages.mpvqt)
[group('check')]
nixpkgs_has attr:
    @ci/check-nixpkgs-has.py {{ quote(attr) }}

# Check: cache.nixos.org has the locked nixpkgs' package at an attribute path (Hydra built it)
[group('check')]
nixpkgs_cached attr:
    @ci/check-nixpkgs-cached.py {{ quote(attr) }}

# Check: the linux-firmware in the locked nixpkgs ships a file (path under /lib/firmware)
[group('check')]
linux_firmware_has path:
    @ci/check-linux-firmware.py {{ quote(path) }}

# Check: GitHub issue (owner/repo, number) is closed as completed
[group('check')]
github_issue_closed repo number:
    @ci/check-github-issue.py {{ quote(repo) }} {{ quote(number) }}

# Check: GitHub repo (owner/repo) has a latest release other than tag
[group('check')]
github_release_newer repo tag:
    @ci/check-github-release.py {{ quote(repo) }} {{ quote(tag) }}
