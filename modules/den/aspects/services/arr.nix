# The *arr stack: Prowlarr finds releases, Sonarr (shows) and Radarr (films)
# pick them, Decypharr fetches them through TorBox, and Sonarr and Radarr
# import them into `media`, where Jellyfin finds them.
#
#   (<services/arr> { media = "/srv/storage/media"; downloads = "/srv/storage/downloads"; })
#
# `media` and `downloads` must be on one file system: an import is then a
# hardlink, instant and without a second copy. Everything here is in the
# group media with umask 0002, so what one service writes the next can
# hardlink, move or delete.
#
# Decypharr runs in its own network namespace (`arr`), reached from here at
# 10.233.0.2 and reaching here at 10.233.0.1, out to the internet only over
# HTTPS and DNS. A VPN later goes in that namespace, in place of the NAT.
#
# Web UIs on localhost and Tailscale (not the LAN): Sonarr 8989, Radarr
# 7878, Prowlarr 9696, Decypharr 8282 (proxied into the namespace). Each asks
# for a login on first visit. The rest is set up in those UIs and kept in
# /var/lib (like Jellyfin):
#
# - Decypharr: TorBox and its API key; Sonarr and Radarr under Arrs, at
#   http://10.233.0.1:8989 and :7878. Download mode is already the default.
# - Sonarr, Radarr: Decypharr as a qBittorrent client at localhost:8282
#   (https://sirrobot01.github.io/decypharr/guides/arrs/), with Remove
#   Completed on; root folders media/shows and media/movies; Jellyfin
#   under Connect, so it rescans on import.
# - Prowlarr: indexers, and Sonarr and Radarr as apps, which it then fills.
{ lib, ... }:
let
  ports = {
    sonarr = 8989;
    radarr = 7878;
    prowlarr = 9696;
    decypharr = 8282;
  };
  # Decypharr's network namespace and the veth pair into it
  netns = {
    name = "arr";
    veth = "ve-arr";
    subnet = "10.233.0.0/30";
    host = "10.233.0.1";
    inside = "10.233.0.2";
  };
in
{
  perSystem =
    { pkgs, ... }:
    {
      ##CHECK: nixpkgs_has(decypharr)
      ## Replace self'.packages.decypharr in modules/den/aspects/services/arr.nix
      ## with pkgs.decypharr, delete packages/decypharr and this perSystem.
      ## Keep the service, unless nixpkgs has a NixOS module for it too
      ## (`services.decypharr`): then use it, keeping what's set here.
      packages.decypharr = pkgs.callPackage ../../../../packages/decypharr { };
    };

  den.aspects.services.arr =
    { media, downloads }:
    {
      name = "arr";
      nixos =
        {
          self',
          host,
          pkgs,
          ...
        }:
        let
          # Group-writable files, for the hardlinks between services
          shared = {
            UMask = lib.mkForce "0002";
          };
          # On the NAS these are a mergerfs pool: don't start before it is
          paths = [
            media
            downloads
          ];

          ip = lib.getExe' pkgs.iproute2 "ip";

          # Before adding them (a restart leaves the old ones), and on stop
          removeForward = ''
            iptables -D FORWARD -i ${netns.veth} -j arr-out 2>/dev/null || true
            iptables -D FORWARD -o ${netns.veth} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || true
            iptables -F arr-out 2>/dev/null || true
            iptables -X arr-out 2>/dev/null || true
            ip6tables -D FORWARD -i ${netns.veth} -j REJECT 2>/dev/null || true
          '';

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
        {
          services = {
            prowlarr.enable = true;
            sonarr.enable = true;
            radarr.enable = true;
          };

          users.groups.media = { };
          users.users.sonarr.extraGroups = [ "media" ];
          users.users.radarr.extraGroups = [ "media" ];

          systemd.services = {
            sonarr = {
              serviceConfig = shared;
              unitConfig.RequiresMountsFor = paths;
            };
            radarr = {
              serviceConfig = shared;
              unitConfig.RequiresMountsFor = paths;
            };

            # The namespace: a veth pair, the host's end at netns.host and the
            # namespace's at netns.inside, its default route back through here
            "netns-${netns.name}" = {
              description = "Network namespace ${netns.name}";
              before = [ "network.target" ];
              wantedBy = [ "multi-user.target" ];
              serviceConfig = {
                Type = "oneshot";
                RemainAfterExit = true;
                ExecStartPre = "-${ip} netns delete ${netns.name}";
                ExecStart = [
                  "${ip} netns add ${netns.name}"
                  "${ip} link add ${netns.veth} type veth peer name eth0 netns ${netns.name}"
                  "${ip} addr add ${netns.host}/30 dev ${netns.veth}"
                  "${ip} link set ${netns.veth} up"
                  "${ip} -n ${netns.name} link set lo up"
                  "${ip} -n ${netns.name} addr add ${netns.inside}/30 dev eth0"
                  "${ip} -n ${netns.name} link set eth0 up"
                  "${ip} -n ${netns.name} route add default via ${netns.host}"
                ];
                # Deleting the namespace deletes the veth pair with it
                ExecStop = "${ip} netns delete ${netns.name}";
              };
            };

            decypharr = {
              description = "Decypharr";
              bindsTo = [ "netns-${netns.name}.service" ];
              after = [ "netns-${netns.name}.service" ];
              wantedBy = [ "multi-user.target" ];
              environment = {
                DECYPHARR_PORT = toString ports.decypharr;
                DECYPHARR_DOWNLOAD_FOLDER = downloads;
                # Hearsay, on by default, is a BitTorrent swarm and DHT node
                # that publishes the hashes of what's added. Off at every
                # start, whatever the web UI saved.
                DECYPHARR_HEARSAY__DISABLED = "true";
                # Go's own resolver, reading the namespace's resolv.conf;
                # glibc's would ask the host's nscd, outside the namespace
                GODEBUG = "netdns=go";
              };
              unitConfig.RequiresMountsFor = [ downloads ];
              serviceConfig = shared // {
                NetworkNamespacePath = "/run/netns/${netns.name}";
                BindReadOnlyPaths = [ "/etc/netns/${netns.name}/resolv.conf:/etc/resolv.conf" ];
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

            # Decypharr's web UI and API on the host's port, for Sonarr and
            # Radarr (localhost) and the browser (Tailscale)
            decypharr-proxy = {
              description = "Decypharr, proxied from the host into its namespace";
              requires = [ "decypharr.service" ];
              after = [ "decypharr.service" ];
              serviceConfig = {
                ExecStart = "${pkgs.systemd}/lib/systemd/systemd-socket-proxyd ${netns.inside}:${toString ports.decypharr}";
                DynamicUser = true;
                PrivateTmp = true;
                ProtectHome = true;
                NoNewPrivileges = true;
                CapabilityBoundingSet = "";
              };
            };
          };
          systemd.sockets.decypharr-proxy = {
            wantedBy = [ "sockets.target" ];
            listenStreams = [ (toString ports.decypharr) ];
          };

          environment.etc."netns/${netns.name}/resolv.conf".text = ''
            # Quad9, reached through the NAT like the rest
            nameserver 9.9.9.9
            nameserver 149.112.112.112
          '';

          # The namespace's way out: masqueraded as the host
          networking.nat = {
            enable = true;
            internalIPs = [ netns.subnet ];
          };

          # setgid: what's created inside stays in the group
          systemd.tmpfiles.rules = [ "d ${downloads} 2775 ${host.owner} media -" ];

          networking.firewall = {
            interfaces.tailscale0.allowedTCPPorts = lib.attrValues ports;

            # From the namespace to here: Sonarr and Radarr only
            interfaces.${netns.veth}.allowedTCPPorts = [
              ports.sonarr
              ports.radarr
            ];

            # From the namespace out: HTTPS (TorBox) and DNS to the internet,
            # nothing to the LAN or Tailscale; no UDP for DHT or uTP, no TCP
            # to peers. Rejected, so a blocked attempt fails at once and
            # shows in Decypharr's log. No IPv6 at all (the namespace has
            # none, and this keeps it so).
            extraCommands = ''
              ${removeForward}
              iptables -N arr-out
              iptables -A arr-out -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
              iptables -A arr-out -d 10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,169.254.0.0/16 -j REJECT
              iptables -A arr-out -p tcp --dport 443 -j ACCEPT
              iptables -A arr-out -p udp --dport 53 -j ACCEPT
              iptables -A arr-out -p tcp --dport 53 -j ACCEPT
              iptables -A arr-out -j REJECT
              iptables -I FORWARD -i ${netns.veth} -j arr-out
              iptables -I FORWARD -o ${netns.veth} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
              ip6tables -I FORWARD -i ${netns.veth} -j REJECT
            '';
            extraStopCommands = removeForward;
          };
        };
    };
}
