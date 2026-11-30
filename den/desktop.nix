# The desktop: 9950X3D + 9070 XT. Its hardware, and what I want only here.
{ den, inputs, ... }:
{
  den.aspects.desktop = {
    includes = [ den.aspects.graphical ];

    nixos =
      { pkgs, config, ... }:
      {
        imports = [
          ../hosts/desktop/hardware-configuration.nix
          ../hosts/desktop/mt7927-bluetooth.nix
        ];

        boot = {
          kernelPackages = pkgs.linuxPackages_zen;

          kernelParams = [
            "amd_pstate=active"

            # Disable Spectre mitigations for max gaming performance (Optional: remove if paranoid)
            "mitigations=off"
            "split_lock_detect=off"

            # RDNA 4 Power Unlocked
            "amdgpu.ppfeaturemask=0xffffffff"
          ];

          extraModulePackages = [ config.boot.kernelPackages.xone ];
        };

        hardware = {
          ckb-next.enable = true;
          xone.enable = true;
        };

        # Prefer the V-Cache CCD (the driver has no kernel parameter, only sysfs)
        services.udev.extraRules = ''
          ACTION=="add|bind", SUBSYSTEM=="platform", DRIVER=="amd_x3d_vcache", ATTR{amd_x3d_mode}="cache"
        '';

        zramSwap.enable = true;

        services.scx-loader = {
          enable = true;
          config = {
            default_sched = "scx_lavd";
            default_mode = "Auto";
            scheds.scx_lavd.auto_mode = [ "--autopilot" ];
          };
        };

        networking.interfaces.enp8s0.wakeOnLan.enable = true;

        system.stateVersion = "25.11"; # initial nixos state
      };

    # Mine, on this host only
    jonatan.homeManager =
      { pkgs, ... }:
      {
        imports = [ "${inputs.nixos-vscode-server}/modules/vscode-server/home.nix" ];

        services.vscode-server.enable = true;

        wayland.windowManager.hyprland.extraLuaFiles.host = ../hosts/desktop/host.lua;

        # Like GNOME on a desktop: the screens go black (still on, so they wake at
        # once), later into standby, and the machine suspends only after an hour.
        # The keyboard and mouse sit on the monitors' USB hub, which stays powered
        # in standby only with the monitors' "keep USB alive" setting on.
        idle = rec {
          blankAfter = 330;
          screenOffAfter = blankAfter + 30 * 60; # black for half an hour
          suspendAfter = 3600;
        };

        home.packages = with pkgs; [
          blender
          rapid-photo-downloader
          hugin
          hdrmerge
          geeqie
          qgis

          heroic
          prismlauncher
          eden
          r2modman
        ];

        # Easyeffects autoload
        xdg.dataFile."easyeffects/autoload/output/DT_990.json".text = builtins.toJSON {
          device = "alsa_output.usb-Generic_USB_Audio-00.HiFi__Headphones__sink";
          device-description = "USB Audio Front Headphones";
          device-profile = "Front Headphones";
          preset-name = "DT_990";
        };
      };
  };
}
