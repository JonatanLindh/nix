# Steam with Gamescope (4K, 160 Hz, HDR), and game tools.
{
  den.aspects.applications.gaming = {
    nixos =
      { pkgs, ... }:
      {
        programs.steam = {
          enable = true;
          gamescopeSession.enable = true;
          remotePlay.openFirewall = true; # Open ports in the firewall for Steam Remote Play
          dedicatedServer.openFirewall = true; # Open ports in the firewall for Source Dedicated Server
          localNetworkGameTransfers.openFirewall = true; # Open ports in the firewall for Steam Local Network Game Transfers
        };

        environment.systemPackages = [ pkgs.gamescope-wsi ];
        networking.firewall.allowedTCPPorts = [ 25565 ]; # Minecraft
        programs.gamescope = {
          enable = true;
          capSysNice = false;
          args = [
            "-W 3840"
            "-H 2160"
            "-r 160"
            "--hdr-enabled"
            "--force-grab-cursor"
          ];
        };
      };

    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          mangohud
          protonup-qt
        ];
      };
  };
}
