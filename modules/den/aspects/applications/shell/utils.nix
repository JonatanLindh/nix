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
          tldr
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
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          ripgrep
          fd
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
      };
  };
}
