#!/usr/bin/env bash
# Runs the status pages against the fake services (fake.py), on
# http://localhost:4100. Give it a command to run instead of `topcoat dev`.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -r "$tmp"' EXIT

echo fake > "$tmp/key"
echo "$(date +%s) se3.example.org:1637" > "$tmp/vpn"
python3 dev/fake.py 4200 &
export FAKE_PID=$!
# The app would ask before they answer, and not again for a minute
until (: < /dev/tcp/127.0.0.1/4200) 2>/dev/null; do sleep 0.1; done
for service in seerr sonarr radarr prowlarr qbittorrent jellyfin; do
  export "${service^^}_URL=http://127.0.0.1:4200/$service" "${service^^}_KEY_FILE=$tmp/key"
done
export STATUS_VPN_FILE=$tmp/vpn STATUS_DISKS="media=/ system=/boot"
export STATUS_SERVICES="systemd-journald" STATUS_JOBS="systemd-tmpfiles-clean"
export STATUS_JELLYFIN_LINK=https://jellyfin.example.org STATUS_SEERR_LINK=https://seerr.example.org
export STATUS_REMOVALS=${STATUS_REMOVALS:-on} STATE_DIRECTORY=$tmp
# What's in the fake files; with FAKE_FILES, a folder with a here.mkv and a
# new.mkv, the real mediainfo reads those
if [ -z "${FAKE_FILES:-}" ]; then PATH=$PWD/dev/bin:$PATH; fi
export HOST=127.0.0.1 PORT=4100
if [ $# -gt 0 ]; then "$@"; else (cd crates/web && topcoat dev); fi
