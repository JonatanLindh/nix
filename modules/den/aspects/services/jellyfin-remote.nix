# Jellyfin from the internet, for a TV that can't run Tailscale:
# https://home.<domain>, answering only the addresses in secrets/jellyfin.yaml.
#
#   <services/jellyfin-remote>
#
# Needs services/jellyfin and services/proxy on the same host, and the home
# router forwarding TCP 443 to this host's port 8443. That port is Jellyfin's
# alone: the forward reaches none of nginx's other virtual hosts, whatever
# name is asked for.
#
# home.<domain> is the home's public address, kept current outside this repo;
# the host's certificate covers it (*.<domain>). When Jellyfin moves to
# another host, move this with it and point the router's forward there.
#
# Who may connect is `jellyfin-remote-allow`: nginx `allow <address>;` lines,
# secret because the repo is public. When the TV gets 403, its address has
# probably changed: `sops secrets/jellyfin.yaml`, then deploy.
{ domain, ... }:
let
  name = "home.${domain}";
  port = 8443;
in
{
  den.aspects.services.jellyfin-remote = {
    nixos =
      { config, ... }:
      {
        sops.secrets.jellyfin-remote-allow = {
          sopsFile = ../../../../secrets/jellyfin.yaml;
          owner = config.services.nginx.user;
          reloadUnits = [ "nginx.service" ];
        };

        services.nginx.virtualHosts.${name} = {
          listen = [
            {
              addr = "0.0.0.0";
              inherit port;
              ssl = true;
            }
          ];
          forceSSL = false;
          onlySSL = true;
          extraConfig = ''
            include ${config.sops.secrets.jellyfin-remote-allow.path};
            deny all;
          '';
          locations."/" = {
            proxyPass = "http://127.0.0.1:8096";
            proxyWebsockets = true;
            # Films go straight through, not by way of temporary files
            extraConfig = "proxy_buffering off;";
          };
        };

        networking.firewall.allowedTCPPorts = [ port ];
      };
  };
}
