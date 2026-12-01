# Hyprland: the compositor, portals and lock screen on the system, and my
# config for it (lua/, and hypridle/hyprlock/hyprpaper/hyprlauncher.nix next
# to this file). Both sides use the hyprland input's package.
{
  # Not following our nixpkgs: the Hyprland cachix builds against Hyprland's
  # own, so following ours would build Hyprland and its libraries locally.
  flake-file.inputs.hyprland.url = "github:hyprwm/hyprland";

  den.aspects.graphical.hyprland = {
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

    homeManager =
      { pkgs, inputs', ... }:
      {
        home.packages = with pkgs; [
          hyprpicker
          grim # portal screenshots (xdph) and the shell's capture overlay
        ];

        services.hyprpolkitagent.enable = true;

        wayland.windowManager.hyprland = {
          enable = true;
          package = inputs'.hyprland.packages.hyprland;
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
