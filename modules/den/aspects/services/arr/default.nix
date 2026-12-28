# The *arr stack: Prowlarr finds releases, Sonarr (shows) and Radarr (films)
# pick them, Decypharr fetches them through TorBox (or qBittorrent through
# the VPN), and Sonarr and Radarr import them into `media`, where Jellyfin
# finds them.
#
#   (<services/arr> {
#     media = "/srv/storage/media";
#     downloads = "/srv/storage/downloads";
#     vpn = {  # optional; from AirVPN's config generator (WireGuard, IPv4)
#       address = "10.x.y.z/32";    # [Interface] Address, the IPv4 one
#       publicKey = "…";            # [Peer] PublicKey
#       endpoints = [               # [Peer] Endpoint, in order of preference
#         "se3.vpn.airdns.org:1637"
#         "europe3.vpn.airdns.org:1637"
#       ];
#       port = 12345;               # optional: forwarded port (Client Area → Ports)
#     };
#   })
#
# `media` and `downloads` must be on one file system: an import is then a
# hardlink, instant and without a second copy. Everything here is in the
# group media with umask 0002, so what one service writes the next can
# hardlink, move or delete.
#
# Network namespaces (_netns.nix), each with a veth pair to the host:
#
# - `arr` (10.233.0.2, the host 10.233.0.1): Decypharr, and the searching:
#   Prowlarr, Jackett and Trawl. Out through NAT on the home IP, HTTPS and
#   DNS (to Quad9, which a router may intercept: at home OpenWrt's sends it
#   on over DNS-over-HTTPS) only. Searches and challenges come from the home IP
#   (over HTTPS: the ISP sees which sites, by their names in TLS, not
#   what's searched), since Cloudflare challenges the VPN's and the site
#   blocks are at the ISP's DNS, not used here; joining a swarm never
#   happens from here.
# - `vpn` (10.233.1.2, the host 10.233.1.1), with `vpn` set: qBittorrent,
#   out only through AirVPN's WireGuard (its keys are the sops secrets
#   airvpn-private-key and airvpn-preshared-key, in secrets/arr.yaml). No
#   tunnel, no way out. It starts on the first of `endpoints`; vpn-watchdog
#   moves it to the next (resolving it anew) after five minutes without a
#   handshake, so a server going down doesn't leave it down. qBittorrent
#   listens on the port AirVPN forwards, so peers can connect in.
#
# Nothing new reaches into either from outside: the host's own services
# connect in, and their web UIs are proxied onto the host's ports.
#
# Jackett, beside Prowlarr (in its namespace), for the indexers Prowlarr
# lacks (AudioBookBay): each is one more indexer in Prowlarr, a Generic
# Torznab one at http://localhost:9117/api/v2.0/indexers/<id>/results/torznab
# with Jackett's API key, so Prowlarr syncs it to the apps like the rest. Its
# API key is fixed, from sops (jackett-api-key), and so are its indexers
# (jackett-indexers, their files in Jackett's Indexers folder as one JSON
# object by id): add one in its web UI, then `just arr-jackett-export`; at
# its next start Jackett has exactly what's exported. Logins in them are
# encrypted with a key in /var/lib/jackett, so they don't survive losing
# that; public ones like AudioBookBay have none.
#
# Seerr takes requests (from its own page, or from Jellyfin's search with the
# Jellyfin Enhanced plugin) and hands them to Sonarr and Radarr. Bazarr adds
# subtitles beside what they import. Recyclarr syncs the TRaSH Guides quality
# profiles (HD and 4K) into Sonarr and Radarr daily.
#
# Sonarr's, Radarr's and Prowlarr's API keys are fixed, from sops
# (sonarr-api-key, radarr-api-key and prowlarr-api-key in secrets/arr.yaml;
# 32 hex characters, e.g. `openssl rand -hex 16`), so what connects to them
# can be set up here rather than by hand.
#
# Web UIs on localhost and Tailscale (not the LAN): Sonarr 8989, Radarr
# 7878, Prowlarr 9696, Jackett 9117, Decypharr 8282, qBittorrent 8080, Seerr
# 5055, Bazarr 6767; and with services/proxy at https://<name>.<host>.<domain>
# (sonarr.desktop.lindh.dev). Each asks for a login on first visit (Jackett's
# password is from sops, jackett-admin-password); for Sonarr, Radarr and
# Prowlarr there's no sign-up form: stop it, set AuthenticationMethod to
# External in its config.xml, start it, and set Forms with a user under
# Settings → General. qBittorrent's settings are all here (`qbittorrentConf`),
# its web UI password and API key from sops (qbittorrent-password, the
# Password_PBKDF2 value without its quotes, and qbittorrent-api-key, in
# secrets/arr.yaml); what's changed in its web UI is reset at its next start.
# How they're wired together is set here too (_tofu.nix, applied by the
# arr-wiring unit with OpenTofu): Sonarr's and Radarr's download clients
# (qBittorrent first with a VPN, then Decypharr, which registers them from
# the credentials it's given), root folders media/shows and media/movies,
# and Jellyfin rescans; Prowlarr's apps (Sonarr, Radarr), its
# proxy (Trawl) with the tag trawl, and its indexers, kept in sops since this
# repository is public (`just arr-indexers-export` writes them from what
# Prowlarr has). Changing one of these by hand lasts until the next apply.
#
# The rest is set up in those UIs and kept in /var/lib (like Jellyfin):
#
# - Decypharr: TorBox and its API key. Download mode is already the default.
# - Seerr: Jellyfin (localhost:8096), Sonarr and Radarr.
# - Bazarr: Sonarr and Radarr, subtitle providers and languages.
{ domain, lib, ... }:
let
  ports = {
    sonarr = 8989;
    radarr = 7878;
    prowlarr = 9696;
    jackett = 9117;
    decypharr = 8282;
    qbittorrent = 8080;
    seerr = 5055;
    bazarr = 6767;
    # Inside the namespaces only
    trawl = 8191;
  };

  # TRaSH Guides profiles, as in Recyclarr's config templates (web-1080p,
  # web-2160p-combined, hd-bluray-web, radarr-remux-2160p-combined); each
  # group scores only the profiles it's meant for. The 4K ones fall back to
  # 1080p when there's no 4K release, and upgrade once there is; for films
  # up to the 4K remux, the disc as it is (some 50-80 GB).
  profile = trash_id: {
    inherit trash_id;
    reset_unmatched_scores.enabled = true;
  };
  groups = map (trash_id: {
    inherit trash_id;
  });
  # Sonarr's series profiles
  webHd = "72dae194fc92bf828f32cde7744e51a1"; # WEB-1080p
  web4k = "c4cadd6b35b95f62c3d47a408e53e2f7"; # WEB-2160p (Combined): 2160p, else 1080p
  # Given the API keys' files (which its module passes in as credentials)
  recyclarr = apiKey: {
    sonarr.series = {
      base_url = "http://localhost:${toString ports.sonarr}";
      api_key._secret = apiKey "sonarr";
      quality_definition.type = "series";
      quality_profiles = [
        (profile webHd)
        # 4K Blu-rays are never grabbed, but rank above WEB, so one picked by
        # hand isn't replaced by a WEB release. The guide has them below, off
        # as well; what isn't listed here goes last, off.
        (
          profile web4k
          // {
            qualities = [
              {
                name = "Bluray-2160p Remux";
                enabled = false;
              }
              {
                name = "Bluray-2160p";
                enabled = false;
              }
              {
                name = "WEB 2160p";
                qualities = [
                  "WEBRip-2160p"
                  "WEBDL-2160p"
                ];
              }
              {
                name = "WEB 1080p";
                qualities = [
                  "WEBRip-1080p"
                  "WEBDL-1080p"
                ];
              }
            ];
          }
        )
      ];
      custom_format_groups.add = groups [
        "158188097a58d7687dee647e04af0da3" # [Optional] Golden Rule HD
        "e3f37512790f00d0e89e54fe5e790d1c" # [Optional] Golden Rule UHD
        "74aff4168620ed49dcc67e92b2c2a5b4" # [Optional] Language Profiles
        "85fae4a2294965b75710ef2989c850eb" # [Streaming Services] HD/UHD boost
        "59c3af66780d08332fdc64e68297098f" # [Unwanted] Unwanted Formats
      ];
    };
    radarr.movies = {
      base_url = "http://localhost:${toString ports.radarr}";
      api_key._secret = apiKey "radarr";
      quality_definition.type = "movie";
      quality_profiles = [
        (profile "d1d67249d3890e49bc12e275d989a7e9") # HD Bluray + WEB
        (profile "d1d310673359205736b4b84acd5ea8c8") # Remux 2160p (Combined)
      ];
      custom_format_groups.add = groups [
        "f8bf8eab4617f12dfdbd16303d8da245" # [Optional] Golden Rule HD
        "ff204bbcecdd487d1cefcefdbf0c278d" # [Optional] Golden Rule UHD
        "a3ac6af01d78e4f21fcb75f601ac96df" # [Unwanted] Unwanted Formats
      ];
    };
  };

  arrNs = {
    name = "arr";
    veth = "ve-arr";
    subnet = "10.233.0.0/30";
    host = "10.233.0.1";
    inside = "10.233.0.2";
    # Quad9
    dns = [
      "9.9.9.9"
      "149.112.112.112"
    ];
  };
  vpnNs = {
    name = "vpn";
    veth = "ve-vpn";
    subnet = "10.233.1.0/30";
    host = "10.233.1.1";
    inside = "10.233.1.2";
    # AirVPN's resolver, reachable through the tunnel only
    dns = "10.128.0.1";
    # AirVPN's generated configs use this MTU
    mtu = "1320";
  };
in
{
  perSystem =
    { pkgs, ... }:
    {
      ##CHECK: nixpkgs_has(decypharr)
      ## Replace self'.packages.decypharr in modules/den/aspects/services/arr/default.nix
      ## with pkgs.decypharr, delete packages/decypharr and this perSystem.
      ## Keep the service, unless nixpkgs has a NixOS module for it too
      ## (`services.decypharr`): then use it, keeping what's set here.
      packages.decypharr = pkgs.callPackage ../../../../../packages/decypharr { };
      packages.arr-tofu = pkgs.callPackage ../../../../../packages/arr-tofu { };
    };

  den.aspects.services.arr =
    {
      media,
      downloads,
      vpn ? null,
    }:
    {
      name = "arr";
      nixos =
        {
          self',
          config,
          host,
          pkgs,
          ...
        }:
        let
          netns = import ./_netns.nix { inherit lib pkgs; };
          withVpn = vpn != null;
          # The web UIs, by name: on Tailscale and behind services/proxy
          webUis = removeAttrs ports ([ "trawl" ] ++ lib.optional (!withVpn) "qbittorrent");
          arrApps = [
            "sonarr"
            "radarr"
            "prowlarr"
          ];
          arrKeys = map (a: "${a}-api-key") arrApps;
          # The wiring between them (_tofu.nix), and what applies it
          wiring = pkgs.writeText "main.tf.json" (
            builtins.toJSON (
              import ./_tofu.nix {
                inherit
                  lib
                  ports
                  media
                  withVpn
                  arrNs
                  ;
                secret = name: config.sops.secrets.${name}.path;
              }
            )
          );
          tofu = self'.packages.arr-tofu;
          trawlEnvironment = port: {
            PORT = toString port;
            # One instance: no Redis
            SESSION_CACHE_DRIVER = "memory";
            REDIS_RETRY_DELAY_MS = "0";
            BROWSER_POOL_SIZE = "1";
            BROWSER_COLD_BOOT = "true";
            BROWSER_IDLE_TIMEOUT_MS = toString (10 * 60 * 1000);
          };
          # The watchdog's state: the endpoint in use, and since when; back to
          # the first whenever the namespace starts
          watchdogState = "/run/vpn-watchdog";
          watchdogReset = toString (
            pkgs.writeShellScript "vpn-watchdog-reset" ''
              mkdir -p ${watchdogState}
              echo 0 > ${watchdogState}/index
              date +%s > ${watchdogState}/switched
            ''
          );
          # Waits up to two minutes for the first endpoint to resolve
          vpnResolveWait = toString (
            pkgs.writeShellScript "vpn-resolve-wait" ''
              endpoint=${lib.escapeShellArg (lib.head vpn.endpoints)}
              for _ in $(seq 120); do
                ${lib.getExe' pkgs.getent "getent"} ahostsv4 "''${endpoint%:*}" > /dev/null && exit 0
                sleep 1
              done
              echo "''${endpoint%:*} didn't resolve within two minutes" >&2
              exit 1
            ''
          );
          # Group-writable files, for the hardlinks between services
          shared = {
            UMask = lib.mkForce "0002";
          };
          # systemd's sandbox, for units whose module sets little of it
          # (`systemd-analyze security <unit>` shows what's left)
          sandbox = {
            CapabilityBoundingSet = "";
            NoNewPrivileges = true;
            PrivateDevices = true;
            PrivateTmp = true;
            PrivateUsers = true;
            ProtectSystem = "strict";
            ProtectHome = true;
            ProtectClock = true;
            ProtectControlGroups = true;
            ProtectHostname = true;
            ProtectKernelLogs = true;
            ProtectKernelModules = true;
            ProtectKernelTunables = true;
            ProtectProc = "invisible";
            RestrictAddressFamilies = [
              "AF_INET"
              "AF_INET6"
              "AF_UNIX"
            ];
            RestrictNamespaces = true;
            RestrictRealtime = true;
            RestrictSUIDSGID = true;
            RemoveIPC = true;
            LockPersonality = true;
            SystemCallArchitectures = "native";
            SystemCallFilter = [
              "@system-service"
              "~@privileged"
            ];
            UMask = "0077";
          };
          # On the NAS these are a mergerfs pool: don't start before it is
          paths = [
            media
            downloads
          ];

          proxies = lib.foldl' lib.recursiveUpdate { } (
            [
              (netns.proxy arrNs sandbox "decypharr" ports.decypharr)
              (netns.proxy arrNs sandbox "prowlarr" ports.prowlarr)
              (netns.proxy arrNs sandbox "jackett" ports.jackett)
            ]
            ++ lib.optionals withVpn [
              (netns.proxy vpnNs sandbox "qbittorrent" ports.qbittorrent)
            ]
          );

          # Before adding them (a restart leaves the old ones), and on stop;
          # the first block is the rules' earlier layout, which a switch from
          # it must remove too
          removeForward = ''
            iptables -D FORWARD -i ${arrNs.veth} -j arr-out 2>/dev/null || true
            iptables -D FORWARD -o ${arrNs.veth} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || true
            iptables -D FORWARD -o ${arrNs.veth} -j REJECT 2>/dev/null || true

            iptables -D FORWARD -j arr-fwd 2>/dev/null || true
            iptables -F arr-fwd 2>/dev/null || true
            iptables -X arr-fwd 2>/dev/null || true
            iptables -F arr-out 2>/dev/null || true
            iptables -X arr-out 2>/dev/null || true
            ip6tables -D FORWARD -i ${arrNs.veth} -j REJECT 2>/dev/null || true
            ip6tables -D FORWARD -i ${vpnNs.veth} -j REJECT 2>/dev/null || true
          '';

          # Jackett's settings, over what it has in ServerConfig.json at each
          # start (what's set only in its web UI stays). Reachable from outside its
          # namespace (the proxy), not updating itself, and solving
          # challenges with Trawl, as Prowlarr does.
          jackettDir = config.services.jackett.dataDir;
          jackettSettings = {
            Port = ports.jackett;
            AllowExternal = true;
            UpdateDisabled = true;
            FlareSolverrUrl = "http://127.0.0.1:${toString ports.trawl}/";
          };

          decypharr = self'.packages.decypharr;
          # Decypharr reads its environment only once a config file exists,
          # and has no variable for the download mode: start it with one
          decypharrConfig = pkgs.writeText "decypharr-config.json" (
            builtins.toJSON {
              default_download_action = "download";
              download_folder = downloads;
            }
          );
        in
        lib.mkMerge [
          {
            sops.secrets =
              lib.genAttrs
                (
                  arrKeys
                  ++ [
                    # Made in Jellyfin (Dashboard → API Keys), for the rescans
                    "jellyfin-api-key"
                    # The indexers, as JSON (_tofu.nix)
                    "prowlarr-indexers"
                  ]
                )
                (_: {
                  sopsFile = ../../../../../secrets/arr.yaml;
                  # The wiring reads them: apply it again when one changes
                  restartUnits = [ "arr-wiring.service" ];
                })
              # Jackett's API key, admin password and indexers, which it reads
              # as it starts
              // lib.genAttrs [ "jackett-api-key" "jackett-admin-password" "jackett-indexers" ] (_: {
                sopsFile = ../../../../../secrets/arr.yaml;
                owner = "jackett";
                restartUnits = [ "jackett.service" ];
              });
            # Each one's API key, as the environment variable that overrides
            # its config.xml
            sops.templates = lib.genAttrs (map (a: "${a}-env") arrApps) (
              name:
              let
                app = lib.removeSuffix "-env" name;
              in
              {
                content = "${lib.toUpper app}__AUTH__APIKEY=${config.sops.placeholder."${app}-api-key"}";
                restartUnits = [ "${app}.service" ];
              }
            );

            services = {
              prowlarr = {
                enable = true;
                environmentFiles = [ config.sops.templates.prowlarr-env.path ];
              };
              sonarr = {
                enable = true;
                environmentFiles = [ config.sops.templates.sonarr-env.path ];
              };
              radarr = {
                enable = true;
                environmentFiles = [ config.sops.templates.radarr-env.path ];
              };
              jackett = {
                enable = true;
                port = ports.jackett;
              };
              bazarr.enable = true;
              seerr = {
                enable = true;
                stateRevision = 1;
              };
              recyclarr = {
                enable = true;
                configuration = recyclarr (app: config.sops.secrets."${app}-api-key".path);
              };
            };

            users.groups.media = { };
            users.users.sonarr.extraGroups = [ "media" ];
            users.users.radarr.extraGroups = [ "media" ];
            users.users.bazarr.extraGroups = [ "media" ];

            systemd.services = proxies.services // {
              sonarr = {
                serviceConfig = shared;
                unitConfig.RequiresMountsFor = paths;
              };
              radarr = {
                serviceConfig = shared;
                unitConfig.RequiresMountsFor = paths;
              };
              # Subtitles beside the videos, which Sonarr and Radarr must be able
              # to replace and delete
              bazarr = {
                serviceConfig = shared;
                unitConfig.RequiresMountsFor = [ media ];
              };

              # Its settings, password and indexers, from here and sops
              # (jackettSettings)
              prowlarr = netns.join arrNs;
              jackett = lib.recursiveUpdate (netns.join arrNs) {
                path = [
                  pkgs.jq
                  pkgs.iconv
                ];
                preStart = ''
                  cd ${jackettDir}
                  key=$(tr -d '[:space:]' < ${config.sops.secrets.jackett-api-key.path})
                  password=$(cat ${config.sops.secrets.jackett-admin-password.path})
                  # As Jackett hashes it: SHA-512 of the password and then the
                  # API key, in UTF-16LE, as lowercase hex
                  hash=$(printf '%s%s' "$password" "$key" | iconv -f UTF-8 -t UTF-16LE | sha512sum | cut -d ' ' -f 1)

                  [ -s ServerConfig.json ] || echo '{}' > ServerConfig.json
                  jq --arg key "$key" --arg hash "$hash" \
                    --argjson settings ${lib.escapeShellArg (builtins.toJSON jackettSettings)} \
                    '. + $settings + { APIKey: $key, AdminPassword: $hash }' ServerConfig.json > ServerConfig.json.new
                  mv ServerConfig.json.new ServerConfig.json

                  rm -rf Indexers
                  mkdir Indexers
                  jq -c 'to_entries[] | select(.key | test("^[A-Za-z0-9._-]+$"))' ${config.sops.secrets.jackett-indexers.path} |
                    while IFS= read -r entry; do
                      jq '.value' <<< "$entry" > "Indexers/$(jq -r '.key' <<< "$entry").json"
                    done
                '';
              };

              # Node.js: its JIT needs writable code (no MemoryDenyWriteExecute)
              # and it reads /proc/meminfo and /proc/cpuinfo (no ProcSubset)
              seerr.serviceConfig = sandbox;

              recyclarr = {
                after = [
                  "sonarr.service"
                  "radarr.service"
                ];
              };
              # Recyclarr runs daily on its timer, which a switch leaves alone;
              # this runs it too at boot and whenever its config changes, so a
              # changed profile reaches Sonarr and Radarr straight away. It only
              # starts the run (as the timer would), so a switch doesn't wait
              # for it, and `systemctl status recyclarr` shows how it went.
              recyclarr-on-change = {
                description = "Run Recyclarr when its config changes";
                wantedBy = [ "multi-user.target" ];
                after = [
                  "sonarr.service"
                  "radarr.service"
                ];
                restartTriggers = [ (builtins.toJSON config.services.recyclarr.configuration) ];
                serviceConfig = {
                  Type = "oneshot";
                  RemainAfterExit = true;
                  ExecStart = "${config.systemd.package}/bin/systemctl start --no-block recyclarr.service";
                };
              };

              # Applies _tofu.nix at boot and whenever it changes. Its state
              # (which objects it made, with the secrets in them) stays here,
              # readable by root alone.
              arr-wiring = {
                description = "Wire Sonarr, Radarr and Prowlarr together";
                wantedBy = [ "multi-user.target" ];
                # Jackett too: Prowlarr tests its indexers as they're added
                wants = [
                  "sonarr.service"
                  "radarr.service"
                  "prowlarr.service"
                  "jackett.service"
                ];
                after = [
                  "sonarr.service"
                  "radarr.service"
                  "prowlarr.service"
                  "jackett.service"
                ];
                restartTriggers = [ wiring ];
                path = [
                  tofu
                  pkgs.curl
                  pkgs.jq
                ];
                serviceConfig = {
                  # Not oneshot: a switch then doesn't wait for it, nor fail
                  # with it (it retries, and `systemctl status arr-wiring`
                  # shows why)
                  Type = "exec";
                  RemainAfterExit = true;
                  StateDirectory = "arr-wiring";
                  StateDirectoryMode = "0700";
                  WorkingDirectory = "/var/lib/arr-wiring";
                  UMask = "0077";
                  # Prowlarr may still be starting, say
                  Restart = "on-failure";
                  RestartSec = "1min";
                };
                script =
                  let
                    api =
                      app: version: path:
                      "curl -sf -H \"X-Api-Key: $(cat ${
                        config.sops.secrets."${app}-api-key".path
                      })\" http://localhost:${toString ports.${app}}/api/${version}/${path}";
                    # A root folder made by hand before this ran is taken over,
                    # not made twice (which they'd refuse)
                    adopt = app: dir: ''
                      if ! tofu state list | grep -qx ${app}_root_folder.${dir}; then
                        id=$(${api app "v3" "rootfolder"} | jq -r '.[] | select(.path == "${media}/${dir}" or .path == "${media}/${dir}/") | .id')
                        [ -z "$id" ] || tofu import -input=false -no-color ${app}_root_folder.${dir} "$id"
                      fi
                    '';
                    # So is an indexer added by hand and then exported, by its
                    # name (Prowlarr's are unique); names as JSON strings, as
                    # they are in the resources' addresses
                    adoptIndexers = ''
                      indexers=$(${api "prowlarr" "v1" "indexer"})
                      jq -c '.[].name' ${config.sops.secrets.prowlarr-indexers.path} | while IFS= read -r name; do
                        address="prowlarr_indexer.indexer[$name]"
                        tofu state list | grep -qxF "$address" && continue
                        id=$(jq --argjson name "$name" '.[] | select(.name == $name) | .id' <<< "$indexers")
                        [ -z "$id" ] || tofu import -input=false -no-color "$address" "$id"
                      done
                    '';
                    # Torrents of an indexer with a seeding time of its own (a
                    # private tracker's rule) go to qBittorrent or wait for it,
                    # never to Decypharr, which doesn't seed by it. Not in
                    # _tofu.nix: these indexers are Prowlarr's to make, and it
                    # keeps this setting. One it adds later gets it at the next
                    # start.
                    keepToQbittorrent = app: ''
                      client=$(${api app "v3" "downloadclient"} | jq '.[] | select(.name == "qBittorrent") | .id')
                      ${api app "v3" "indexer"} | jq -c --argjson client "$client" '.[]
                        | select(any(.fields[]; (.name | startswith("seedCriteria.") and endswith("eedTime")) and (.value // 0) > 0))
                        | select(.downloadClientId != $client)
                        | .downloadClientId = $client' | while IFS= read -r indexer; do
                        id=$(jq .id <<< "$indexer")
                        ${api app "v3" "indexer/$id?forceSave=true"} -X PUT --json @- -o /dev/null <<< "$indexer"
                      done
                    '';
                  in
                  ''
                    for app in ${lib.concatStringsSep " " arrApps} jackett; do
                      for _ in $(seq 60); do
                        case $app in
                          prowlarr) ${api "prowlarr" "v1" "system/status"} >/dev/null && break ;;
                          sonarr) ${api "sonarr" "v3" "system/status"} >/dev/null && break ;;
                          radarr) ${api "radarr" "v3" "system/status"} >/dev/null && break ;;
                          # Its indexers are tested through Prowlarr as they're added
                          jackett) curl -sf -o /dev/null http://localhost:${toString ports.jackett}/UI/Login && break ;;
                        esac
                        sleep 2
                      done
                    done

                    ln -sf ${wiring} main.tf.json
                    # The providers are pinned here (packages/arr-tofu); the lock
                    # file's checksums would only refuse them once a nixpkgs
                    # update rebuilds them
                    rm -f .terraform.lock.hcl
                    tofu init -input=false -no-color
                    ${adopt "sonarr" "shows"}
                    ${adopt "radarr" "movies"}
                    ${adoptIndexers}
                    tofu apply -input=false -auto-approve -no-color
                    ${lib.optionalString withVpn (
                      lib.concatMapStrings keepToQbittorrent [
                        "sonarr"
                        "radarr"
                      ]
                    )}
                  '';
              };

              # `arr`: out through the host (NAT, and the firewall's arr-out)
              netns-arr = netns.unit arrNs [
                "${netns.ip} -n ${arrNs.name} route add default via ${arrNs.host}"
              ];

              decypharr = lib.recursiveUpdate (netns.join arrNs) {
                description = "Decypharr";
                wantedBy = [ "multi-user.target" ];
                environment = {
                  DECYPHARR_PORT = toString ports.decypharr;
                  DECYPHARR_DOWNLOAD_FOLDER = downloads;
                  # Hearsay, on by default, is a BitTorrent swarm and DHT node
                  # that publishes the hashes of what's added. Off at every
                  # start, whatever the web UI saved.
                  DECYPHARR_HEARSAY__DISABLED = "true";
                  # Go's own resolver, reading the namespace's resolv.conf
                  GODEBUG = "netdns=go";
                };
                unitConfig.RequiresMountsFor = [ downloads ];
                serviceConfig = shared // {
                  # Nothing here torrents: downloads are HTTPS from TorBox.
                  # Should something try to (Hearsay back on, a new feature),
                  # it can't listen (only the web UI's port can be bound), and
                  # the namespace lets it out only on HTTPS and DNS.
                  SocketBindAllow = [ "tcp:${toString ports.decypharr}" ];
                  SocketBindDeny = "any";

                  ExecStartPre = "${pkgs.coreutils}/bin/cp --no-clobber --no-preserve=mode ${decypharrConfig} %S/decypharr/config.json";
                  ExecStart = "${lib.getExe decypharr} --config %S/decypharr";
                  Restart = "on-failure";

                  DynamicUser = true;
                  SupplementaryGroups = [ "media" ];
                  StateDirectory = "decypharr";
                  StateDirectoryMode = "0700";
                  ReadWritePaths = [ downloads ];

                  CapabilityBoundingSet = "";
                  NoNewPrivileges = true;
                  PrivateDevices = true;
                  ProtectClock = true;
                  ProtectControlGroups = true;
                  ProtectHostname = true;
                  ProtectKernelLogs = true;
                  ProtectKernelModules = true;
                  ProtectKernelTunables = true;
                  ProtectProc = "invisible";
                  RestrictAddressFamilies = [
                    "AF_INET"
                    "AF_INET6"
                    "AF_UNIX"
                  ];
                  RestrictNamespaces = true;
                  RestrictRealtime = true;
                  LockPersonality = true;
                  SystemCallArchitectures = "native";
                  SystemCallFilter = [
                    "@system-service"
                    "~@privileged"
                  ];
                };
              };

              podman-trawl = {
                bindsTo = [ "netns-${arrNs.name}.service" ];
                partOf = [ "netns-${arrNs.name}.service" ];
                after = [ "netns-${arrNs.name}.service" ];
              };
            };
            systemd.sockets = proxies.sockets;

            # Trawl: solves Cloudflare and similar challenges for Prowlarr (as a
            # FlareSolverr), in Prowlarr's namespace. A container: Camoufox, its
            # browser, isn't in nixpkgs. Firefox starts on the first request
            # that needs it and stops after ten idle minutes.
            virtualisation.podman.enable = true;
            virtualisation.oci-containers.containers.trawl = {
              ##CHECK: github_release_newer(germondai/trawl, v2.0.1)
              ## Keep this marker, with its tag set to the new release.
              ## Update the tag and the digest to the latest release: the digest
              ## is the image index's, `skopeo inspect --raw docker://IMAGE:TAG |
              ## sha256sum`. Read the release notes for changed environment
              ## variables first.
              image = "ghcr.io/germondai/trawl:2.0.1@sha256:75f2a84f57b366666cfa27b641927308312c8348f7b7531ca17cfe7c20e0f6d9";
              environment = trawlEnvironment ports.trawl;
              extraOptions = [
                "--network=ns:/run/netns/${arrNs.name}"
                "--shm-size=1g"
                "--security-opt=no-new-privileges"
                # The host's resolver (Tailscale's) is out of reach from there
              ]
              ++ map (ip: "--dns=${ip}") arrNs.dns;
            };

            environment.etc."netns/${arrNs.name}/resolv.conf".text = ''
              # Quad9, reached through the NAT like the rest
              ${lib.concatMapStrings (ip: "nameserver ${ip}\n") arrNs.dns}'';

            # `arr`'s way out: masqueraded as the host
            networking.nat = {
              enable = true;
              internalIPs = [ arrNs.subnet ];
            };

            # setgid: what's created inside stays in the group
            systemd.tmpfiles.rules = [
              "d ${downloads} 2775 ${host.owner} media -"
              "d ${media}/audiobooks 2775 ${host.owner} media -"
              "d ${media}/books 2775 ${host.owner} media -"
            ];

            services.nginx.virtualHosts = lib.mapAttrs' (
              name: port:
              lib.nameValuePair "${name}.${host.name}.${domain}" {
                locations."/" = {
                  proxyPass = "http://127.0.0.1:${toString port}";
                  proxyWebsockets = true;
                  # An interactive search answers only once every indexer
                  # has, which can take longer than the default minute
                  extraConfig = lib.optionalString (lib.elem name arrApps) "proxy_read_timeout 5m;";
                };
              }
            ) webUis;

            networking.firewall = {
              interfaces.tailscale0.allowedTCPPorts = lib.attrValues webUis;

              # From the namespaces to here: Sonarr and Radarr only
              # (Decypharr's and Prowlarr's calls to them)
              interfaces.${arrNs.veth}.allowedTCPPorts = [
                ports.sonarr
                ports.radarr
              ];

              # Forwarded traffic of the namespaces, in arr-fwd:
              # - out of `arr`: HTTPS and DNS to the internet (arr-out), nothing
              #   to the LAN or Tailscale; no UDP for DHT or uTP, no TCP to
              #   peers. Rejected, so a blocked attempt fails at once and shows
              #   in the log.
              # - out of `vpn`: nothing; its traffic is WireGuard's, from the
              #   host itself.
              # - into either: only replies; new connections come from the
              #   host itself (not forwarded), never from the LAN or Tailscale
              # - no IPv6 at all (neither has any, and this keeps it so)
              extraCommands = ''
                ${removeForward}
                iptables -N arr-out
                iptables -A arr-out -d 10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,169.254.0.0/16 -j REJECT
                iptables -A arr-out -p tcp --dport 443 -j ACCEPT
                iptables -A arr-out -p udp --dport 53 -j ACCEPT
                iptables -A arr-out -p tcp --dport 53 -j ACCEPT
                iptables -A arr-out -j REJECT

                iptables -N arr-fwd
                iptables -A arr-fwd -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
                ${lib.optionalString withVpn ''
                  iptables -A arr-fwd -i ${vpnNs.veth} -j REJECT
                  iptables -A arr-fwd -o ${vpnNs.veth} -j REJECT
                ''}
                iptables -A arr-fwd -o ${arrNs.veth} -j REJECT
                iptables -A arr-fwd -i ${arrNs.veth} -j arr-out
                iptables -I FORWARD -j arr-fwd

                ip6tables -I FORWARD -i ${arrNs.veth} -j REJECT
                ${lib.optionalString withVpn "ip6tables -I FORWARD -i ${vpnNs.veth} -j REJECT"}
              '';
              extraStopCommands = removeForward;
            };
          }

          (lib.mkIf withVpn {
            # `vpn`: WireGuard to AirVPN as its only route out. The tunnel's interface is made here
            # and moved in: its own UDP stays on the host's network, while
            # everything inside can only use the tunnel.
            sops.secrets =
              lib.genAttrs
                [
                  "airvpn-private-key"
                  "airvpn-preshared-key"
                  "qbittorrent-password"
                  "qbittorrent-api-key"
                ]
                (_: {
                  sopsFile = ../../../../../secrets/arr.yaml;
                  # The wiring reads them: apply it again when one changes
                  restartUnits = [ "arr-wiring.service" ];
                });

            # qBittorrent's whole config, written over its own at each start
            # (with the secrets, so not in the store)
            sops.templates."qBittorrent.conf" = {
              owner = "qbittorrent";
              restartUnits = [ "qbittorrent.service" ];
              content = lib.generators.toINI { } {
                BitTorrent = {
                  # In `downloads` beside `media`, for the hardlinks; each
                  # category in its own folder below (automatic management)
                  "Session\\DefaultSavePath" = "${downloads}/qbittorrent";
                  "Session\\DisableAutoTMMByDefault" = false;
                  "Session\\QueueingSystemEnabled" = false;
                  # Torrent traffic on the tunnel alone, not only by its route:
                  # with the tunnel gone it stops instead of trying eth0
                  "Session\\Interface" = "wg-${vpnNs.name}";
                  "Session\\InterfaceName" = "wg-${vpnNs.name}";
                  # Public torrents: seed to ratio 1 or for a day, then stop;
                  # Sonarr and Radarr remove what they've imported once it has
                  # (they refuse a client that removes it itself, maybe before
                  # the import). They set their own limits per torrent, e.g.
                  # for a private tracker's rules.
                  "Session\\GlobalMaxRatio" = 1;
                  "Session\\GlobalMaxSeedingMinutes" = 24 * 60;
                  "Session\\ShareLimitAction" = "Stop";
                  # Bytes/s: 35 MiB/s, leaving room on the uplink
                  "Session\\GlobalUPSpeedLimit" = 35 * 1024 * 1024;
                };
                WebUI = {
                  Username = "qbittorrent";
                  Password_PBKDF2 = ''"${config.sops.placeholder.qbittorrent-password}"'';
                  APIKey = config.sops.placeholder.qbittorrent-api-key;
                };
              };
            };

            systemd.services = {
              netns-vpn =
                lib.recursiveUpdate
                  (netns.unit vpnNs [
                    watchdogReset
                    # network-online.target can come before DNS works (at
                    # boot it did, and `wg set` failed on the hostname)
                    vpnResolveWait
                    "-${netns.ip} link delete wg-${vpnNs.name}"
                    "${netns.ip} link add wg-${vpnNs.name} type wireguard"
                    "${lib.getExe' pkgs.wireguard-tools "wg"} set wg-${vpnNs.name} private-key %d/private-key peer \${WG_PEER} preshared-key %d/preshared-key endpoint \${WG_ENDPOINT} allowed-ips 0.0.0.0/0 persistent-keepalive 15"
                    "${netns.ip} link set wg-${vpnNs.name} netns ${vpnNs.name}"
                    "${netns.ip} -n ${vpnNs.name} addr add \${WG_ADDRESS} dev wg-${vpnNs.name}"
                    "${netns.ip} -n ${vpnNs.name} link set wg-${vpnNs.name} mtu ${vpnNs.mtu} up"
                    "${netns.ip} -n ${vpnNs.name} route add default dev wg-${vpnNs.name}"
                  ])
                  {
                    after = [ "network-online.target" ];
                    wants = [ "network-online.target" ];
                    before = lib.mkForce [ ];
                    environment = {
                      WG_ADDRESS = vpn.address;
                      WG_PEER = vpn.publicKey;
                      WG_ENDPOINT = lib.head vpn.endpoints;
                    };
                    serviceConfig.LoadCredential = [
                      "private-key:${config.sops.secrets.airvpn-private-key.path}"
                      "preshared-key:${config.sops.secrets.airvpn-preshared-key.path}"
                    ];
                  };

              # Every minute: after five without a handshake, the tunnel
              # moves to the next endpoint. Resolved here on the host, since
              # inside there's no DNS without the tunnel.
              vpn-watchdog = {
                description = "Move the VPN to another endpoint when it's down";
                requisite = [ "netns-${vpnNs.name}.service" ];
                after = [ "netns-${vpnNs.name}.service" ];
                path = [
                  pkgs.iproute2
                  pkgs.wireguard-tools
                  pkgs.getent
                ];
                serviceConfig.Type = "oneshot";
                script = ''
                  endpoints=(${lib.escapeShellArgs vpn.endpoints})
                  state=${watchdogState}
                  now=$(date +%s)
                  last=$(ip netns exec ${vpnNs.name} wg show wg-${vpnNs.name} latest-handshakes | cut -f2)
                  switched=$(cat $state/switched)
                  # For services/status, which can't look inside the namespace
                  echo "''${last:-0} ''${endpoints[$(cat $state/index)]}" > $state/status.new
                  mv $state/status.new $state/status
                  # Healthy, or given time since the last move (or start)
                  if [ $((now - ''${last:-0})) -lt 300 ] || [ $((now - switched)) -lt 300 ]; then
                    exit 0
                  fi

                  i=$(( ($(cat $state/index) + 1) % ''${#endpoints[@]} ))
                  endpoint=''${endpoints[$i]}
                  echo $i > $state/index
                  echo $now > $state/switched
                  address=$(getent ahostsv4 "''${endpoint%:*}" | head -n 1 | cut -d ' ' -f 1)
                  if [ -z "$address" ]; then
                    echo "no handshake for 5 minutes, and $endpoint doesn't resolve" >&2
                    exit 1
                  fi
                  ip netns exec ${vpnNs.name} wg set wg-${vpnNs.name} peer ${lib.escapeShellArg vpn.publicKey} endpoint "$address:''${endpoint##*:}"
                  echo "no handshake for 5 minutes: moved to $endpoint ($address)"
                '';
              };

              qbittorrent = lib.recursiveUpdate (netns.join vpnNs) {
                unitConfig.RequiresMountsFor = [ downloads ];
                serviceConfig = shared;
              };
            };

            systemd.timers.vpn-watchdog = {
              wantedBy = [ "timers.target" ];
              timerConfig = {
                OnBootSec = "1min";
                OnUnitActiveSec = "1min";
              };
            };

            # Peers connect in on AirVPN's forwarded port, through the tunnel
            # (the namespace has no firewall of its own, and AirVPN forwards
            # only this port)
            services.qbittorrent = {
              enable = true;
              configFile = config.sops.templates."qBittorrent.conf".path;
              webuiPort = ports.qbittorrent;
              torrentingPort = lib.mkIf (vpn ? port) vpn.port;
            };
            users.users.qbittorrent.extraGroups = [ "media" ];

            # `sudo ip netns exec vpn wg show`, to check the tunnel
            environment.systemPackages = [ pkgs.wireguard-tools ];

            environment.etc."netns/${vpnNs.name}/resolv.conf".text = ''
              # AirVPN's, through the tunnel
              nameserver ${vpnNs.dns}
            '';
          })
        ];
    };
}
