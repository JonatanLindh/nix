# VS Code with extensions from nix-vscode-extensions. The overlay goes on the
# host's nixpkgs, which Home Manager shares (useGlobalPkgs).
{ inputs, ... }:
{
  flake-file.inputs = {
    nix-vscode-extensions = {
      url = "github:nix-community/nix-vscode-extensions";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixos-vscode-server = {
      url = "github:msteen/nixos-vscode-server";
      flake = false;
    };
  };

  den.aspects.applications.editors.vscode = {
    nixos = {
      nixpkgs.overlays = [ inputs.nix-vscode-extensions.overlays.default ];
    };

    homeManager =
      { pkgs, ... }:
      {
        programs.vscode = {
          enable = true;
          profiles.default.extensions = with pkgs.nix-vscode-extensions.vscode-marketplace; [
            ms-toolsai.jupyter
            ms-toolsai.jupyter-renderers
            marimo-team.vscode-marimo
            pkief.material-icon-theme
            ms-python.python
            mechatroner.rainbow-csv
            ms-vscode-remote.remote-ssh
            charliermarsh.ruff
            astral-sh.ty
          ];
        };
      };

    # The VS Code server, for connecting from VS Code on other machines
    server = {
      homeManager = {
        imports = [ "${inputs.nixos-vscode-server}/modules/vscode-server/home.nix" ];
        services.vscode-server.enable = true;
      };
    };
  };
}
