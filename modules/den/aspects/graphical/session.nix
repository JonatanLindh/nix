# The graphical session's plumbing: GPU userspace, networking, keyring, and
# what Wayland apps need to find each other.
{ phone, ... }:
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

    homeManager = {
      # Mounts removable drives as they appear
      services.udiskie.enable = true;
      # The phone link (the shell's phone pill talks to kdeconnectd over D-Bus); the
      # shell is the UI, so no tray indicator
      services.kdeconnect = {
        enable = true;
        indicator = false;
      };
      # Set with kwriteconfig6, key by key: kdeconnectd writes the rest of these files itself.
      qt.kde.settings = {
        # KDE Connect reaches the phone at its Tailscale address rather than by LAN
        # broadcast, so it's linked from anywhere.
        "kdeconnect/config".General.customDevices = phone.address;
        # Copying here doesn't send it to the phone (passwords included); the shell's
        # "Send clipboard" still does, on demand.
        "kdeconnect/${phone.kdeconnect}/kdeconnect_clipboard/config".General.autoShare = false;
      };
    };
  };
}
