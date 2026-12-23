# Audiobookshelf: audiobooks and podcasts from `media`, with listening
# progress synced between its web UI and apps.
#
#   (<services/audiobookshelf> { media = "/srv/storage/media"; })
#
# The web UI is on port 13378, on the LAN and Tailscale (like Jellyfin), and
# at https://audiobookshelf.<host>.<domain> with services/proxy. It
# asks for a root user on first visit. Libraries go there too: Audiobooks
# at media/audiobooks (one folder per book, Author/Title/…) and Podcasts at
# media/podcasts, which it downloads into itself. The rest (users, progress,
# covers and metadata) is kept in /var/lib/audiobookshelf.
{ domain, lib, ... }:
let
  port = 13378;
in
{
  den.aspects.services.audiobookshelf =
    { media }:
    {
      name = "audiobookshelf";
      nixos =
        { host, ... }:
        {
          services.audiobookshelf = {
            enable = true;
            host = "0.0.0.0";
            inherit port;
            openFirewall = true;
          };

          services.nginx.virtualHosts."audiobookshelf.${host.name}.${domain}".locations."/" = {
            proxyPass = "http://127.0.0.1:${toString port}";
            proxyWebsockets = true;
            # Uploads are whole audiobooks
            extraConfig = "client_max_body_size 0;";
          };

          users.groups.media = { };
          users.users.audiobookshelf.extraGroups = [ "media" ];
          # setgid: what's created inside stays in the group
          systemd.tmpfiles.rules = [
            "d ${media}/audiobooks 2775 ${host.owner} media -"
            "d ${media}/podcasts 2775 ${host.owner} media -"
          ];

          # The module sets none of systemd's sandbox. Node.js: its JIT needs
          # writable code (no MemoryDenyWriteExecute). It writes podcasts,
          # uploads and tags into `media`, group-writable for the others there.
          systemd.services.audiobookshelf = {
            unitConfig.RequiresMountsFor = [ media ];
            serviceConfig = {
              UMask = "0002";
              ReadWritePaths = [ media ];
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
              RestrictAddressFamilies = [
                "AF_INET"
                "AF_INET6"
                "AF_UNIX"
              ];
              RestrictNamespaces = true;
              RestrictRealtime = true;
              RestrictSUIDSGID = true;
              LockPersonality = true;
              SystemCallArchitectures = "native";
              SystemCallFilter = [
                "@system-service"
                "~@privileged"
                # It sets the owner of what it writes: to itself (no
                # capability, so it can't give files to anyone else)
                "@chown"
              ];
            };
          };
        };
    };
}
