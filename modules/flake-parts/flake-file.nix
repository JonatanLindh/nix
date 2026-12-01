# flake.nix is generated from this and every module's `flake-file.inputs`
# (flake-file, https://flake-file.denful.dev): `just write-flake` after
# changing an input; `just check` fails while flake.nix is stale. Each input
# is declared in the module that uses it; the ones here are the flake's own.
{ inputs, ... }:
{
  imports = [ (inputs.flake-file.flakeModules.dendritic or { }) ];

  flake-file = {
    description = "NixOS and home-manager configuration for desktop and xps";

    inputs = {
      flake-file.url = "github:denful/flake-file";
      nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
      flake-parts = {
        url = "github:hercules-ci/flake-parts";
        inputs.nixpkgs-lib.follows = "nixpkgs";
      };
      import-tree.url = "github:vic/import-tree";
    };
  };
}
