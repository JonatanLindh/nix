# Hyprland: the compositor, portals and lock screen on the system, and my
# config for it (lua/, and hypridle/hyprlock/hyprpaper/hyprlauncher.nix next
# to this file). Both sides use nixpkgs' Hyprland release.
{ lib, self, ... }:
let
  # Each Home Manager user's generated config (the hypr/*.lua it puts in
  # ~/.config) must load in the host's Hyprland: `Hyprland --verify-config`,
  # which needs no display, GPU or session. This only proves the config loads;
  # keybind callbacks and dispatchers run later.
  verifyConfig =
    host: nixos:
    let
      inherit (nixos) pkgs;
      hyprland = nixos.config.programs.hyprland.package;
      users = lib.filterAttrs (
        _: hm: hm.wayland.windowManager.hyprland.enable
      ) nixos.config.home-manager.users;
      configOf =
        user: hm:
        pkgs.linkFarm "hyprland-config-${host}-${user}" (
          lib.mapAttrsToList
            (name: file: {
              inherit name;
              path = file.source;
            })
            (
              lib.filterAttrs (name: _: lib.hasPrefix "hypr/" name && lib.hasSuffix ".lua" name) hm.xdg.configFile
            )
        );
    in
    pkgs.runCommand "hyprland-config-check-${host}" { } ''
      status=0
      verify() {
        local user=$1 dir=$TMPDIR/$1 s=0
        # Copies, not the store symlinks: Hyprland resolves the config path
        # and looks for require()d files next to the resolved file.
        mkdir -p "$dir/config" "$dir/runtime"
        cp -rL --no-preserve=mode "$2/hypr" "$dir/config/hypr"
        timeout 60 env -i HOME="$dir" XDG_CONFIG_HOME="$dir/config" XDG_RUNTIME_DIR="$dir/runtime" \
          ${hyprland}/bin/Hyprland --verify-config -c "$dir/config/hypr/hyprland.lua" >"$dir/log" 2>&1 || s=$?
        case $s in
          0) echo "${host} ($user): Hyprland config ok" ;;
          1)
            echo "${host} ($user): Hyprland config has errors"
            # Only the result section; the rest is startup noise
            sed -n '/Config parsing result/,$p' "$dir/log" | sed '1d;/^$/d' | sed "s|$dir/config/|~/.config/|g"
            echo "(~/.config/hypr/general.lua and lib.lua come from modules/den/aspects/graphical/hyprland/lua/," \
              "hyprland.lua is generated from modules/den/aspects/graphical/hyprland/default.nix and host files." \
              "API stubs: ${hyprland}/share/hypr/stubs, example config: ${hyprland}/share/hypr/hyprland.lua)"
            status=1
            ;;
          *)
            echo "${host} ($user): Hyprland --verify-config did not finish (exit $s)"
            tail -n 20 "$dir/log"
            status=1
            ;;
        esac
      }
      ${lib.concatStrings (lib.mapAttrsToList (user: hm: "verify ${user} ${configOf user hm}\n") users)}
      [ "$status" -eq 0 ] || exit 1
      touch $out
    '';
in
{
  # `nix flake check` (or .github/scripts/verify-hyprland.sh <host>)
  perSystem =
    { system, ... }:
    {
      checks =
        lib.mapAttrs' (host: nixos: lib.nameValuePair "hyprland-${host}" (verifyConfig host nixos))
          (
            lib.filterAttrs (
              _: nixos: nixos.pkgs.stdenv.hostPlatform.system == system && nixos.config.programs.hyprland.enable
            ) self.nixosConfigurations
          );
    };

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
