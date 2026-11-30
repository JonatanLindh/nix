# Hyprland: compositor, portals and lock screen on the system, my config for
# it in Home Manager (modules/home/graphical/hyprland). Both use the same
# package, from the hyprland input.
{
  den.aspects.hyprland = {
    nixos =
      { pkgs, inputs', ... }:
      {
        programs.hyprland = {
          enable = true;
          withUWSM = true;
          package = inputs'.hyprland.packages.hyprland;
          portalPackage = inputs'.hyprland.packages.xdg-desktop-portal-hyprland;
        };

        xdg.portal = {
          enable = true;
          extraPortals = with pkgs; [
            xdg-desktop-portal-gtk
            kdePackages.xdg-desktop-portal-kde # file chooser only
          ];
          # Replaces the hyprland-portals.conf shipped with xdph, so repeat its default.
          config.hyprland = {
            default = [
              "hyprland"
              "gtk"
            ];
            "org.freedesktop.impl.portal.FileChooser" = [ "kde" ];
          };
        };

        security.pam.services.hyprlock = { };

        environment.systemPackages = [
          pkgs.brightnessctl
          inputs'.hyprland.packages.hyprland
        ];
      };

    provides.to-users.homeManager =
      { inputs', ... }:
      {
        imports = [ ../modules/home/graphical/hyprland ];
        wayland.windowManager.hyprland.package = inputs'.hyprland.packages.hyprland;
      };
  };
}
