# The desktop: 9950X3D + 9070 XT. Its hardware, and what I want only here.
{ __findFile, ... }:
{
  den.hosts.x86_64-linux.desktop = {
    gpu = "amd";
    march = "znver5";
    sshHostKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4BX24Qw4AuEy0ES5pQFNTmovHi29rSpOEt0W75iL4A";
    builder = {
      maxJobs = 32;
      speedFactor = 2;
      supportedFeatures = [
        "nixos-test"
        "benchmark"
        "big-parallel"
        "kvm"
      ];
      # sshHostKey with the comment root@desktop, base64 as nix.buildMachines
      # wants it (nixpkgs' lib can't encode base64)
      publicHostKey = "c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSUc0QlgyNFF3NEF1RXkwRVM1cFFGTlRtb3ZIaTI5clNwT0V0MFc3NWlMNEEgcm9vdEBkZXNrdG9w";
    };
    users.jonatan.sshKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGk4THpF1vNxTi0n3U1X1hj4f8HdxtDv8nhQpCbM22Qc";
  };

  den.aspects.desktop = {
    includes = [
      <roles/default>
      (<core/tmp> "ram")
      <roles/workstation>
      <roles/dev>
      <roles/gaming>
      <hardware/mt7927-bluetooth>
      <applications/editors/vscode/server>
      <applications/graphics/greycard>
      <services/proxy>
      # The NAS's path, so a copy of /var/lib/jellyfin works there
      (<services/jellyfin> { media = "/srv/storage/media"; })
      <services/jellyfin-remote>
      (<services/audiobookshelf> { media = "/srv/storage/media"; })
      (<services/readmeabook> {
        media = "/srv/storage/media";
        downloads = "/srv/storage/downloads";
      })
      (<services/arr> {
        media = "/srv/storage/media";
        downloads = "/srv/storage/downloads";
        # AirVPN, from its config generator (WireGuard, IPv4); the
        # keys are in secrets/arr.yaml
        vpn = {
          address = "10.163.57.93/32";
          publicKey = "PyLCXAQT8KkM4T+dUsOQfn+Ub3pGxfGlxkIApuig+hk=";
          # Sweden, else anywhere in Europe
          endpoints = [
            "se3.vpn.airdns.org:1637"
            "europe3.vpn.airdns.org:1637"
          ];
          # Forwarded to qBittorrent (Client Area → Ports)
          port = 47701;
        };
      })
      (<services/status> {
        disks.media = "/srv/storage/media";
        disks.system = "/";
        removals = "on";
      })
    ];

    nixos =
      { pkgs, config, ... }:
      {
        imports = [ ../../../hosts/desktop/hardware-configuration.nix ];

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

    # Its users' side (host-aspects)
    homeManager =
      { pkgs, ... }:
      {
        wayland.windowManager.hyprland.extraLuaFiles.host = ../../../hosts/desktop/host.lua;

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
