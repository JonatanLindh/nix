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
#
# A service `shared` (schema.nix) gives to this host also answers at
# <service>.<domain> (jellyfin.lindh.dev), whose CNAME at Cloudflare points
# at <host>.<domain>.
{
  __findFile,
  domain,
  shared,
  ...
}:
{
  den.aspects.services.proxy = {
    includes = [ <services/acme> ];

    nixos =
      {
        config,
        host,
        lib,
        ...
      }:
      let
        cert = "${host.name}.${domain}";
        suffix = ".${host.name}.${domain}";
        # This host's shared services
        mine = lib.attrNames (lib.filterAttrs (_: h: h == host.name) shared);
      in
      {
        # Defaults for every virtual host: the wildcard certificate, HTTPS
        # only, and its shared name if it has one
        options.services.nginx.virtualHosts = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule (
              { name, ... }:
              let
                service = lib.removeSuffix suffix name;
              in
              {
                useACMEHost = lib.mkDefault cert;
                forceSSL = lib.mkDefault true;
                serverAliases = lib.optional (
                  lib.hasSuffix suffix name && lib.elem service mine
                ) "${service}.${domain}";
              }
            )
          );
        };

        config = {
          assertions = map (service: {
            assertion = config.services.nginx.virtualHosts ? "${service}${suffix}";
            message = "schema.nix shares ${service} from ${host.name}, which has no ${service}${suffix} to serve it";
          }) mine;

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
