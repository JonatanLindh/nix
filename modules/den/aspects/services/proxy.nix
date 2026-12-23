# nginx in front of the host's web UIs, with HTTPS on their names:
# <service>.<host>.<domain> (jellyfin.nas.lindh.dev), from the host's
# wildcard certificate (services/acme).
#
#   <services/proxy>
#
# Only on Tailscale: ports 80 and 443 are open on tailscale0 alone. The names
# are public DNS at Cloudflare (DNS only, not proxied), pointing at the
# host's Tailscale address, so they work on any device in the tailnet:
#   <host>.<domain>     A  <the host's Tailscale IPv4>
#   *.<host>.<domain>   A  the same
#
# A service gets its name by declaring a virtual host here, as Jellyfin does:
#   services.nginx.virtualHosts."jellyfin.${host.name}.${domain}".locations."/" = {
#     proxyPass = "http://127.0.0.1:8096";
#     proxyWebsockets = true;
#   };
# Its certificate and the redirect to HTTPS are this aspect's defaults for
# every virtual host; without this aspect, the declaration does nothing.
# A name nothing declares gets its connection closed.
{ __findFile, domain, ... }:
{
  den.aspects.services.proxy = {
    includes = [ <services/acme> ];

    nixos =
      { host, lib, ... }:
      let
        cert = "${host.name}.${domain}";
      in
      {
        # Defaults for every virtual host: the wildcard certificate, HTTPS only
        options.services.nginx.virtualHosts = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule {
              useACMEHost = lib.mkDefault cert;
              forceSSL = lib.mkDefault true;
            }
          );
        };

        config = {
          services.nginx = {
            enable = true;
            recommendedProxySettings = true;
            recommendedTlsSettings = true;
            recommendedOptimisation = true;
            recommendedGzipSettings = true;

            # Anything else (another name, the bare IP): closed, no page
            virtualHosts."_" = {
              default = true;
              addSSL = true;
              forceSSL = false;
              locations."/".return = "444";
            };
          };

          # The certificate's files are group acme
          users.users.nginx.extraGroups = [ "acme" ];

          networking.firewall.interfaces.tailscale0.allowedTCPPorts = [
            80
            443
          ];
        };
      };
  };
}
