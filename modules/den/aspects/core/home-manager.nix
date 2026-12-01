# How Home Manager runs on my hosts. den imports its NixOS module and sends
# each user's homeManager config to it.
{
  # den imports its NixOS module for hosts with Home Manager users
  flake-file.inputs.home-manager = {
    url = "github:nix-community/home-manager";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  den.aspects.core.home-manager = {

    nixos = {
      home-manager = {
        useGlobalPkgs = true;
        useUserPackages = true;
      };
    };

  };
}
