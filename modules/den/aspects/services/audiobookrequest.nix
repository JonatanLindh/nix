# AudioBookRequest: requests for audiobooks, searched by Audible's catalog,
# handed to Chaptarr (<services/arr>), which finds, downloads and imports
# them into media/audiobooks, where Audiobookshelf has them.
#
#   (<services/audiobookrequest> { media = "/srv/storage/media"; })
#
# The web UI is on port 8000, on localhost and Tailscale (like Seerr), with
# a login form. Its root admin is the host's owner, with the password from
# sops (audiobookrequest-root-password in secrets/arr.yaml), made on its
# first start (later changes to the secret don't change it).
#
# Its settings are rows in its database; audiobookrequest-settings writes
# these at each start, over what's set in its UI:
#
# - Chaptarr as the backend, at localhost:8789 with its API key (sops,
#   chaptarr-api-key, as <services/arr> has it); requests go there at once
#   (Auto Download) for trusted users and admins. Chaptarr needs an
#   audiobook root folder and quality profile as its defaults.
# - Audiobookshelf at localhost:13378, with an API token (sops,
#   audiobookshelf-api-token: made in Audiobookshelf, Settings → API Keys),
#   and its library whose folder is media/audiobooks, to mark what's there
#   already and rescan it when a request is fulfilled.
#
# The rest (users, requests, notifications, ranking) is set in its UI and
# kept in /var/lib/audiobookrequest.
{ lib, ... }:
let
  port = 8000;
  chaptarr = "http://localhost:8789";
  audiobookshelf = "http://localhost:13378";
  # Its own user, by a fixed id (the image has no way to take one at start)
  id = 2731;
  dataDir = "/var/lib/audiobookrequest";
in
{
  den.aspects.services.audiobookrequest =
    { media }:
    {
      name = "audiobookrequest";
      nixos =
        {
          config,
          host,
          pkgs,
          ...
        }:
        {
          sops.secrets =
            lib.genAttrs
              [
                "chaptarr-api-key"
                "audiobookshelf-api-token"
                "audiobookrequest-root-password"
              ]
              (_: {
                sopsFile = ../../../../secrets/arr.yaml;
                restartUnits = [ "audiobookrequest-settings.service" ];
              });
          # The root admin, read only on its first start
          sops.templates.audiobookrequest-env.content = ''
            ABR_APP__INIT_ROOT_USERNAME=${host.owner}
            ABR_APP__INIT_ROOT_PASSWORD=${config.sops.placeholder.audiobookrequest-root-password}
          '';

          virtualisation.podman.enable = true;
          virtualisation.oci-containers.containers.audiobookrequest = {
            ##CHECK: github_release_newer(markbeep/AudioBookRequest, v2.0.3)
            ## Update the tag and the digest to the latest release: the digest
            ## is the image index's, `skopeo inspect --raw docker://IMAGE:TAG |
            ## sha256sum`. Read the release notes for changed environment
            ## variables, settings keys (audiobookrequest-settings writes
            ## them) and Chaptarr integration changes first.
            image = "docker.io/markbeep/audiobookrequest:2.0.3@sha256:cbf2e62b75eb85892f7620e9fd642ca15f0ff1da7d207ba188949e1d0e74ea33";
            user = "${toString id}:${toString id}";
            environment = {
              ABR_APP__PORT = toString port;
              ABR_APP__FORCE_LOGIN_TYPE = "forms";
            }
            // lib.optionalAttrs (config.time.timeZone != null) { TZ = config.time.timeZone; };
            environmentFiles = [ config.sops.templates.audiobookrequest-env.path ];
            volumes = [
              "${dataDir}:/config"
              # Its own resolv.conf: Podman copies the host's as the container
              # starts, which at boot is before Tailscale has written its
              # nameservers into it (leaving none). Quad9; a store path, so a
              # change recreates the container.
              "${pkgs.writeText "audiobookrequest-resolv.conf" ''
                nameserver 9.9.9.9
                nameserver 149.112.112.112
              ''}:/etc/resolv.conf:ro"
            ];
            # The host's network: Chaptarr and Audiobookshelf are on its
            # localhost
            extraOptions = [
              "--network=host"
              "--cap-drop=all"
              "--security-opt=no-new-privileges"
            ];
          };

          # Writes its settings into its database (the config table, key and
          # value) once it has made it, as its user (the database is in WAL
          # mode: files made beside it must stay its own). It reads them from
          # there whenever it needs them, so no restart. Not oneshot: a
          # switch doesn't wait for it, and it retries (Audiobookshelf may
          # still be starting, or have no such library yet).
          systemd.services.audiobookrequest-settings = {
            description = "Write AudioBookRequest's settings";
            wantedBy = [ "podman-audiobookrequest.service" ];
            after = [
              "podman-audiobookrequest.service"
              "audiobookshelf.service"
            ];
            partOf = [ "podman-audiobookrequest.service" ];
            path = [
              pkgs.sqlite
              pkgs.curl
              pkgs.jq
            ];
            serviceConfig = {
              Type = "exec";
              RemainAfterExit = true;
              Restart = "on-failure";
              RestartSec = "1min";
              User = "audiobookrequest";
              Group = "audiobookrequest";
              LoadCredential = [
                "chaptarr-api-key:${config.sops.secrets.chaptarr-api-key.path}"
                "audiobookshelf-api-token:${config.sops.secrets.audiobookshelf-api-token.path}"
              ];
              ReadWritePaths = [ dataDir ];
              CapabilityBoundingSet = "";
              NoNewPrivileges = true;
              PrivateDevices = true;
              PrivateTmp = true;
              ProtectSystem = "strict";
              ProtectHome = true;
              ProtectKernelTunables = true;
              ProtectKernelModules = true;
              ProtectControlGroups = true;
              RestrictAddressFamilies = [
                "AF_INET"
                "AF_INET6"
                "AF_UNIX"
              ];
              SystemCallArchitectures = "native";
              SystemCallFilter = [
                "@system-service"
                "~@privileged"
              ];
              UMask = "0077";
            };
            script = ''
              db=${dataDir}/db.sqlite
              credential() { tr -d '[:space:]' < "$CREDENTIALS_DIRECTORY/$1"; }

              # Made, with its tables, on its first start
              for _ in $(seq 60); do
                sqlite3 "$db" 'SELECT 1 FROM config LIMIT 1' > /dev/null 2>&1 && break
                sleep 2
              done

              sql=""
              # SQL strings: ' doubled
              set_key() {
                value=$(printf '%s' "$2" | sed "s/'/'''/g")
                sql+="INSERT INTO config (key, value) VALUES ('$1', '$value')"
                sql+=" ON CONFLICT (key) DO UPDATE SET value = excluded.value;"
              }
              set_key download_backend chaptarr
              set_key chaptarr_base_url ${chaptarr}
              set_key chaptarr_api_key "$(credential chaptarr-api-key)"
              set_key quality_auto_download 1

              # Audiobookshelf's library of media/audiobooks, by its folder
              token=$(credential audiobookshelf-api-token)
              library=$(
                curl -sf -H "Authorization: Bearer $token" ${audiobookshelf}/api/libraries |
                  jq -r --arg dir ${media}/audiobooks \
                    '[.libraries[] | select(any(.folders[]; .fullPath | rtrimstr("/") == $dir))][0].id // empty'
              ) || true
              set_key abs_base_url ${audiobookshelf}
              set_key abs_api_token "$token"
              set_key abs_check_downloaded 1
              [ -z "$library" ] || set_key abs_library_id "$library"

              sqlite3 -cmd '.timeout 10000' "$db" "BEGIN; $sql COMMIT;"

              if [ -z "$library" ]; then
                echo "Audiobookshelf has no library with the folder ${media}/audiobooks (or isn't up): trying again" >&2
                exit 1
              fi
            '';
          };

          users.users.audiobookrequest = {
            uid = id;
            isSystemUser = true;
            group = "audiobookrequest";
          };
          users.groups.audiobookrequest.gid = id;
          systemd.tmpfiles.rules = [
            "d ${dataDir} 0700 audiobookrequest audiobookrequest -"
          ];

          networking.firewall.interfaces.tailscale0.allowedTCPPorts = [ port ];
        };
    };
}
