# Playing video and music.
{
  den.aspects.applications.media = {
    # Spotify Connect and local discovery
    nixos = {
      networking.firewall = {
        allowedTCPPorts = [ 57621 ];
        allowedUDPPorts = [ 5353 ];
      };
    };

    homeManager =
      { config, pkgs, ... }:
      {
        home.packages = [
          pkgs.spotify
          pkgs.jellyfin-desktop
        ];

        programs.mpv = {
          enable = true;
          config = {
            vo = "gpu-next";
            profile = "gpu-hq";
            gpu-api = "vulkan";
            gpu-context = "waylandvk";
            target-colorspace-hint = "auto";
          };
        };

        # Jellyfin Desktop's embedded mpv draws into its Qt window (vo=libmpv,
        # OpenGL) and reads only this file, so it can't share mpv.conf: its
        # vo, gpu-api and gpu-context would fight that, and
        # target-colorspace-hint needs gpu-next. The rest carries over.
        # It also renders HDR as SDR (an sRGB window).
        xdg.configFile."mpvqt/mpvqt.conf".text = ''
          profile=${config.programs.mpv.config.profile}
        '';

        # For HDR: a cast target in the web UI ("play on <host>") that plays
        # in its own mpv window, so the whole mpv config applies
        services.jellyfin-mpv-shim = {
          enable = true;
          mpvConfig = config.programs.mpv.config;
        };
      };
  };
}
