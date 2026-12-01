# The graphical session's plumbing: GPU userspace, networking, keyring, and
# what Wayland apps need to find each other.
{
  den.aspects.graphical.session = {
    nixos =
      { pkgs, ... }:
      {
        hardware.graphics = {
          enable = true;
          enable32Bit = true;
        };
        environment.systemPackages = [ pkgs.libva-utils ];

        environment.sessionVariables = {
          NIXOS_OZONE_WL = "1";
          GTK_IM_MODULE = "simple";
        };

        networking = {
          networkmanager.enable = true;
          firewall = {
            enable = true;
            allowedTCPPortRanges = [
              {
                from = 1714;
                to = 1764;
              } # KDE Connect
            ];
            allowedUDPPortRanges = [
              {
                from = 1714;
                to = 1764;
              } # KDE Connect
            ];
          };
        };

        services = {
          gnome.gnome-keyring.enable = true;
          geoclue2.enable = true;
        };
        programs.dconf.enable = true;
      };

    # Mounts removable drives as they appear
    homeManager = {
      services.udiskie.enable = true;
    };
  };
}
