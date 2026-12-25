# Command-line tools, for every user (system) and mine (home).
{
  den.aspects.applications.shell.utils = {
    nixos =
      { pkgs, ... }:
      {
        environment.systemPackages = with pkgs; [
          btop
          fzf
          skim
          wget
          curl
          tlrc
          usbutils
          pciutils

          # archives
          zip
          xz
          unzip
          p7zip
        ];
      };

    homeManager =
      { pkgs, config, ... }:
      {
        home.packages = with pkgs; [
          ripgrep
          fd
          jq
          fastfetch
        ];

        programs = {
          herdr = {
            enable = true;
            settings = { };
          };
          aria2 = {
            enable = true;
            settings = { };
          };
        };

        # herdr's server, running from login: its workspaces (and the agents in them) outlive
        # any terminal, and the desktop shell runs its background Claude tasks there.
        systemd.user.services.herdr = {
          Unit.Description = "herdr server (terminal workspaces for coding agents)";
          Service = {
            ExecStart = "${config.programs.herdr.package}/bin/herdr server";
            Restart = "on-failure";
          };
          Install.WantedBy = [ "default.target" ];
        };
      };
  };
}
