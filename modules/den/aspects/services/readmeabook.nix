# ReadMeABook: requests for audiobooks (and their ebooks), searched by
# Audible's catalog, which it fulfils itself: it searches Prowlarr's
# indexers (Prowlarr's API, so every search goes out from Prowlarr's
# namespace like the *arr apps'), sends the best release to
# qBittorrent (through the VPN), copies the finished files into
# media/audiobooks (the originals stay to seed) and has Audiobookshelf scan.
#
#   (<services/readmeabook> {
#     media = "/srv/storage/media";
#     downloads = "/srv/storage/downloads";
#   })
#
# The web UI is on port 3030 (fixed by its image), on localhost and
# Tailscale, and at https://readmeabook.<host>.<domain> with services/proxy. Its first visit is a setup wizard, whose settings are rows in
# its database (some encrypted with a key it makes on its first start), so
# they're set there rather than here:
#
# - Admin account: the host's owner.
# - Library: Audiobookshelf, http://localhost:13378, an API token (made in
#   Audiobookshelf, Settings → API Keys), the library of media/audiobooks.
# - Prowlarr: http://localhost:9696, its API key (prowlarr-api-key in
#   secrets/arr.yaml); its indexers, with priorities.
# - Download client: qBittorrent, http://localhost:8080, its web UI login.
# - Paths: downloads `downloads`/readmeabook (qBittorrent sees the same
#   paths), media `media`/audiobooks.
# - Audible region: an English store (US or UK). Changing it later can
#   request books again.
#
# Ebooks (Settings → E-book Sidecar) come from the same Prowlarr search
# (Indexer Search) or Anna's Archive, a direct HTTPS download from the
# host (no indexer for it in Prowlarr, which hands on only torrents and
# NZBs), tried first when both are on.
#
# Its PostgreSQL and Redis are the host's rather than the ones in its image,
# which on the host's network would listen on the host's 5432 and 6379 with
# no password. PostgreSQL through its socket, as the readmeabook user (the
# app) or root (its entrypoint's own queries), both mapped to the role
# readmeabook; Redis on 127.0.0.1:6380 with a password made on the first
# start. The image takes a database or Redis at localhost or 127.0.0.1 for
# its own, so their URLs name other hosts: the database's is ignored for
# its socket, Redis's is given 127.0.0.1 by --add-host.
#
# The rest (users, requests, notifications, ranking) is set in its UI and
# kept in its database and /var/lib/readmeabook.
{ domain, lib, ... }:
let
  port = 3030;
  redisPort = 6380;
  redisHost = "readmeabook-redis";
  dataDir = "/var/lib/readmeabook";
in
{
  den.aspects.services.readmeabook =
    { media, downloads }:
    {
      name = "readmeabook";
      nixos =
        {
          config,
          host,
          pkgs,
          ...
        }:
        {
          services.postgresql = {
            enable = true;
            ensureDatabases = [ "readmeabook" ];
            ensureUsers = [
              {
                name = "readmeabook";
                ensureDBOwnership = true;
              }
            ];
            authentication = ''
              local readmeabook readmeabook peer map=readmeabook
            '';
            identMap = ''
              readmeabook readmeabook readmeabook
              readmeabook root        readmeabook
            '';
          };

          services.redis.servers.readmeabook = {
            enable = true;
            port = redisPort;
            bind = "127.0.0.1";
            requirePassFile = "${dataDir}/redis-password";
          };

          # Redis's password, made once; and its URL with the user and group
          # ids for the container (the group media has no fixed gid)
          systemd.services.readmeabook-redis-password = {
            description = "Make ReadMeABook's Redis password";
            requiredBy = [
              "redis-readmeabook.service"
              "podman-readmeabook.service"
            ];
            before = [
              "redis-readmeabook.service"
              "podman-readmeabook.service"
            ];
            path = [ pkgs.openssl ];
            serviceConfig = {
              Type = "oneshot";
              RemainAfterExit = true;
              UMask = "0077";
            };
            script = ''
              [ -s ${dataDir}/redis-password ] || openssl rand -hex 32 > ${dataDir}/redis-password
            '';
          };

          virtualisation.podman.enable = true;
          virtualisation.oci-containers.containers.readmeabook = {
            ##CHECK: github_release_newer(kikootwo/readmeabook, v1.4.0)
            ## Keep this marker, with its tag set to the new release.
            ## Update the tag and the digest to the latest release: the digest
            ## is the image index's, `skopeo inspect --raw docker://IMAGE:TAG |
            ## sha256sum`. Read the release notes for changed environment
            ## variables and entrypoint changes (how it tells an outside
            ## database or Redis from its own) first.
            image = "ghcr.io/kikootwo/readmeabook:1.4.0@sha256:0a25c054677cd3c72961ccec4aa3b030387ebea99c32b439ca9739c2780f5409";
            environment = {
              DATABASE_URL = "postgresql://readmeabook@postgresql/readmeabook?host=/run/postgresql";
              UMASK = "002";
            }
            // lib.optionalAttrs (config.time.timeZone != null) { TZ = config.time.timeZone; };
            # PUID, PGID and REDIS_URL
            environmentFiles = [ "/run/readmeabook.env" ];
            volumes = [
              "${dataDir}/config:/app/config"
              "${dataDir}/cache:/app/cache"
              "/run/postgresql:/run/postgresql"
              "${downloads}:${downloads}"
              "${media}:${media}"
              # Its own resolv.conf: Podman copies the host's as the container
              # starts, which at boot is before Tailscale has written its
              # nameservers into it (leaving none). Quad9; a store path, so a
              # change recreates the container.
              "${pkgs.writeText "readmeabook-resolv.conf" ''
                nameserver 9.9.9.9
                nameserver 149.112.112.112
              ''}:/etc/resolv.conf:ro"
            ];
            # The host's network: Prowlarr, qBittorrent, Audiobookshelf and
            # Redis are on its localhost. It starts as root, to give its
            # files to PUID:PGID and run the app as them.
            extraOptions = [
              "--network=host"
              "--add-host=${redisHost}:127.0.0.1"
              "--security-opt=no-new-privileges"
            ];
          };
          systemd.services.podman-readmeabook = {
            after = [
              "postgresql-setup.service"
              "redis-readmeabook.service"
            ];
            requires = [
              "postgresql-setup.service"
              "redis-readmeabook.service"
            ];
            path = [ pkgs.getent ];
            preStart = ''
              (
                umask 0077
                printf 'PUID=%s\nPGID=%s\nREDIS_URL=redis://:%s@${redisHost}:${toString redisPort}\n' \
                  "$(id -u readmeabook)" "$(getent group media | cut -d: -f3)" \
                  "$(cat ${dataDir}/redis-password)" > /run/readmeabook.env
              )
            '';
            unitConfig.RequiresMountsFor = [
              downloads
              media
            ];
          };

          users.users.readmeabook = {
            isSystemUser = true;
            group = "media";
          };
          systemd.tmpfiles.rules = [
            "d ${dataDir} 0750 root root -"
            "d ${dataDir}/config 0750 readmeabook media -"
            "d ${dataDir}/cache 0750 readmeabook media -"
            # setgid: what qBittorrent and it make inside stays in the group
            "d ${downloads}/readmeabook 2775 readmeabook media -"
          ];

          networking.firewall.interfaces.tailscale0.allowedTCPPorts = [ port ];

          services.nginx.virtualHosts."readmeabook.${host.name}.${domain}".locations."/" = {
            proxyPass = "http://127.0.0.1:${toString port}";
            proxyWebsockets = true;
          };
        };
    };
}
