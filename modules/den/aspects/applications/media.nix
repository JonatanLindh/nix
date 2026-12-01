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
      { pkgs, ... }:
      {
        home.packages = [ pkgs.spotify ];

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
      };
  };
}
