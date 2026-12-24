# Hyprland: the compositor, portals and lock screen on the system, and my
# config for it (lua/, and hypridle/hyprlock/hyprpaper/hyprlauncher.nix next
# to this file). Both sides use nixpkgs' Hyprland release.
{
  den.aspects.graphical.hyprland = {
    nixos =
      { pkgs, ... }:
      {
        programs.hyprland = {
          enable = true;
          withUWSM = true;
          package = pkgs.hyprland;
          portalPackage = pkgs.xdg-desktop-portal-hyprland;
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
          pkgs.hyprland
        ];
      };

    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          hyprpicker
          grim # portal screenshots (xdph) and the shell's capture overlay
        ];

        services.hyprpolkitagent.enable = true;

        wayland.windowManager.hyprland = {
          enable = true;
          package = pkgs.hyprland;
          # The portal comes from the NixOS module.
          portalPackage = null;
          # UWSM manages the session and graphical-session.target
          systemd.enable = false;

          # Issue restore tokens by default so Electron apps only show the share picker once
          xdph.settings.screencopy.allow_token_by_default = true;

          # Hosts can add auto-loaded files (e.g. extraLuaFiles.host) for host-only
          # settings; those load before extraConfig's require("general").
          extraLuaFiles = {
            lib = {
              content = ./lua/lib.lua;
              autoLoad = false;
            };
            general = {
              content = ./lua/general.lua;
              autoLoad = false;
            };
          };
          extraConfig = ''
            require("general")
          '';
        };
      };
  };
}
