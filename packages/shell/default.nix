# The desktop shell, as the flake package `shell`; its aspect (service, applets) is
# modules/den/aspects/graphical/shell.nix. The package itself is ./nix/package.nix;
# development happens in devenv (./devenv.nix).
{ pkgs, inputs, ... }:
pkgs.callPackage ./nix/package.nix { craneLib = inputs.crane.mkLib pkgs; }
