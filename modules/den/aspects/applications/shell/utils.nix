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
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          ripgrep
          fd
          jq
          fastfetch
        ];

        programs = {
          aria2 = {
            enable = true;
            settings = { };
          };
        };
      };
  };
}
