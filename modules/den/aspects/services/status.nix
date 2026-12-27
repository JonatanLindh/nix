# The home server's status pages (packages/status): how requests are going,
# for the family, and at /admin the streams, downloads and health, for a
# Jellyfin administrator.
#
#   (<services/status> {
#     disks.media = "/srv/storage/media";  # shown with their free space
#     removals = "on";  # default "list"
#   })
#
# At https://status.<host>.<domain>, through services/proxy alone: its login
# cookie needs HTTPS. It asks the services on this host that are enabled
# (services/arr, services/jellyfin) with their API keys from sops; what it
# knows is in memory, save for who's logged in (/var/lib/status). Of systemd it asks how their
# units are, and of the VPN what vpn-watchdog last wrote.
#
# Whoever logs in with their Jellyfin account can cancel what they asked for,
# and ask to have deleted what's here (kept in /var/lib/status), which an
# administrator does. That removes it from Sonarr or Radarr, Seerr and
# qBittorrent; but torrents of an indexer with a seeding time of its own
# (Prowlarr → the indexer → Seed Time) seed for that long first. With
# `removals` = "list" it only says what would go, on the page and in the log
# (`journalctl -u status -g removal`); "off" has none of it.
#
# When Sonarr or Radarr won't import a download because it prefers the copy
# that's here, an administrator can compare the two files and pick one, at
# /admin/downloads; that's done whatever `removals` is.
#
# Seerr makes its own API key: `just seerr-key-set` puts it into
# secrets/arr.yaml, and until then there are no requests to see. Do it again
# if it's ever regenerated in Seerr.
{
  domain,
  inputs,
  shared,
  ...
}:
{
  perSystem =
    { pkgs, ... }:
    {
      packages.status = import ../../../../packages/status { inherit pkgs inputs; };
    };

  den.aspects.services.status =
    {
      disks ? { },
      removals ? "list",
    }:
    {
      name = "status";
      nixos =
        {
          self',
          config,
          host,
          lib,
          pkgs,
          ...
        }:
        let
          port = 4380;
          inherit (config) services;
          # Is it in the file? Names aren't encrypted. A secret that isn't
          # there would fail the build.
          hasSeerrKey = lib.hasInfix "\nseerr-api-key:" (builtins.readFile ../../../../secrets/arr.yaml);

          localhost = port: "http://127.0.0.1:${toString port}";
          urls =
            lib.genAttrs (lib.filter (app: services.${app}.enable) [
              "sonarr"
              "radarr"
              "prowlarr"
            ]) (app: localhost services.${app}.settings.server.port)
            // lib.optionalAttrs services.qbittorrent.enable {
              qbittorrent = localhost services.qbittorrent.webuiPort;
            }
            // lib.optionalAttrs services.jellyfin.enable { jellyfin = localhost 8096; }
            // lib.optionalAttrs (services.seerr.enable && hasSeerrKey) {
              seerr = localhost services.seerr.port;
            };
          key = app: "${app}-api-key";

          # Those of these that this host has
          units = lib.filter (unit: config.systemd.services ? ${unit});
          address =
            service:
            "https://${service}${
              lib.optionalString (shared.${service} or "" != host.name) ".${host.name}"
            }.${domain}";
        in
        {
          sops.secrets =
            lib.mapAttrs' (app: _: lib.nameValuePair (key app) { restartUnits = [ "status.service" ]; }) urls
            // lib.optionalAttrs (urls ? seerr) {
              ${key "seerr"} = {
                sopsFile = ../../../../secrets/arr.yaml;
                restartUnits = [ "status.service" ];
              };
            };

          systemd.services.status = {
            description = "Status pages";
            wantedBy = [ "multi-user.target" ];
            after = [ "network.target" ];
            # systemctl; and mediainfo, for what's in two files to choose from
            path = [
              config.systemd.package
              pkgs.mediainfo
            ];
            environment = {
              HOST = "127.0.0.1";
              PORT = toString port;
              STATUS_SERVICES = toString (units [
                "sonarr"
                "radarr"
                "prowlarr"
                "jackett"
                "decypharr"
                "qbittorrent"
                "seerr"
                "bazarr"
                "podman-trawl"
                "jellyfin"
                "audiobookshelf"
                "podman-readmeabook"
              ]);
              STATUS_JOBS = toString (units [
                "arr-wiring"
                "recyclarr"
              ]);
              STATUS_REMOVALS = removals;
              STATUS_DISKS = toString (lib.mapAttrsToList (name: path: "${name}=${path}") disks);
            }
            // lib.mapAttrs' (app: lib.nameValuePair "${lib.toUpper app}_URL") urls
            // lib.optionalAttrs (config.systemd.services ? vpn-watchdog) {
              STATUS_VPN_FILE = "/run/vpn-watchdog/status";
            }
            // lib.optionalAttrs services.jellyfin.enable { STATUS_JELLYFIN_LINK = address "jellyfin"; }
            // lib.optionalAttrs services.seerr.enable { STATUS_SEERR_LINK = address "seerr"; };

            serviceConfig = {
              ExecStart = lib.getExe self'.packages.status;
              LoadCredential = map (app: "${key app}:${config.sops.secrets.${key app}.path}") (
                lib.attrNames urls
              );
              Restart = "on-failure";
              RestartSec = 5;

              DynamicUser = true;
              StateDirectory = "status";
              StateDirectoryMode = "0700";
              CapabilityBoundingSet = "";
              NoNewPrivileges = true;
              PrivateDevices = true;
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
              LockPersonality = true;
              MemoryDenyWriteExecute = true;
              SystemCallArchitectures = "native";
              SystemCallFilter = [
                "@system-service"
                "~@privileged"
              ];
              UMask = "0077";
            };
          };

          services.nginx.virtualHosts."status.${host.name}.${domain}".locations."/" = {
            proxyPass = localhost port;
            # Live updates
            proxyWebsockets = true;
          };
        };
    };
}
