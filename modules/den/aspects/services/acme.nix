# Let's Encrypt certificates for the host: <host>.<domain>,
# *.<host>.<domain> (e.g. jellyfin.nas.lindh.dev) and *.<domain> (the
# shared names, jellyfin.lindh.dev), in
# /var/lib/acme/<host>.<domain>/, renewed automatically.
#
#   <services/acme>
#
# Proven over DNS (the DNS-01 challenge: a TXT record at Cloudflare), so the
# host needn't be reachable from the internet; its services can stay on the
# LAN and Tailscale. A web server that serves them joins the group acme
# (e.g. `users.users.nginx.extraGroups = [ "acme" ];`) and points at the
# directory above.
#
# The Cloudflare API token is `cloudflare-dns-token` in secrets/acme.yaml:
# a token (My Profile → API Tokens → Create Token → "Edit zone DNS") limited
# to Zone · DNS · Edit on this one zone. Replace it with
# `sops secrets/acme.yaml`, then deploy; `systemctl start acme-<host>.<domain>`
# fetches the certificate at once instead of at the next renewal.
{ domain, ... }:
{
  den.aspects.services.acme = {
    nixos =
      { config, host, ... }:
      let
        name = "${host.name}.${domain}";
      in
      {
        sops.secrets.cloudflare-dns-token.sopsFile = ../../../../secrets/acme.yaml;

        security.acme = {
          acceptTerms = true;
          # No email: Let's Encrypt no longer sends expiry warnings, and the
          # repo is public
          certs.${name} = {
            # *.<domain> covers <host>.<domain> and the shared names
            # (services/proxy); Let's Encrypt refuses a name a wildcard in
            # the same request covers
            domain = "*.${domain}";
            extraDomainNames = [ "*.${name}" ];
            dnsProvider = "cloudflare";
            # Find the zone through Cloudflare, not the host's resolver
            # (Tailscale's MagicDNS, the LAN's)
            dnsResolver = "1.1.1.1:53";
            credentialFiles.CLOUDFLARE_DNS_API_TOKEN_FILE =
              config.sops.secrets.cloudflare-dns-token.path;
          };
        };

        # Wait for the TXT record instead of checking that it's out: the
        # check asks Cloudflare's nameservers without recursion, and the home
        # router answers all DNS itself (whatever the address), refusing those.
        # Cloudflare has it everywhere within seconds.
        systemd.services."acme-order-renew-${name}".environment.LEGO_DNS_PROPAGATION_WAIT = "30s";
      };
  };
}
