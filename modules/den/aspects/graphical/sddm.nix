# Login screen: SDDM on Wayland with the Silent theme.
{ inputs, ... }:
{
  flake-file.inputs.silentSDDM = {
    url = "github:uiriansan/SilentSDDM";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  den.aspects.graphical.sddm = {

    nixos = {
      imports = [ inputs.silentSDDM.nixosModules.default ];

      services.displayManager.sddm = {
        enable = true;
        wayland = {
          enable = true;
          compositor = "kwin";
        };
        settings.Theme.CursorTheme = "breeze_cursors";
      };

      programs.silentSDDM = {
        enable = true;
        theme = "default";
      };
    };

  };
}
