{ lib, ... }:
{
  den.aspects.core.tailscale = {
    nixos =
      { host, pkgs, ... }:
      {
        services.tailscale = {
          enable = true;
          # Let the host's owner drive tailscale (set/up/down/serve/funnel) without sudo, e.g. from the bar.
          extraSetFlags = [ "--operator=${host.owner}" ];
        };
        networking.firewall.checkReversePath = "loose";
        powerManagement.resumeCommands = lib.mkAfter "${pkgs.systemd}/bin/systemctl restart tailscaled";
      };
  };
}
