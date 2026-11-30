{
  description = "NixOS and home-manager configuration for desktop and xps";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    blueprint = {
      url = "github:numtide/blueprint";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    hyprland.url = "github:hyprwm/hyprland";

    # Built against our nixpkgs (see modules/home/graphical/qt.nix) so the plugin
    # matches the Qt the apps use; not packaged in nixpkgs yet.
    hyprqt6engine = {
      url = "github:hyprwm/hyprqt6engine";
      flake = false;
    };

    zen-browser = {
      url = "github:0xc000022070/zen-browser-flake/beta";
      inputs = {
        nixpkgs.follows = "nixpkgs";
        home-manager.follows = "home-manager";
      };
    };

    firefox = {
      url = "github:nix-community/flake-firefox-nightly";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    gitalias = {
      url = "github:GitAlias/gitalias";
      flake = false;
    };

    # Builds the desktop shell's dependencies (packages/shell) in a derivation of their own, so a
    # change to the shell doesn't rebuild them.
    crane.url = "github:ipetkov/crane";

    nixos-vscode-server = {
      url = "github:msteen/nixos-vscode-server";
      flake = false;
    };

    nix-vscode-extensions = {
      url = "github:nix-community/nix-vscode-extensions";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    silentSDDM = {
      url = "github:uiriansan/SilentSDDM";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Secrets (modules/nixos/secrets.nix)
    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Load blueprint
  outputs =
    inputs:
    inputs.blueprint {
      inherit inputs;
    };
}
