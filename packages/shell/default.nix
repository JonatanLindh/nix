# The desktop shell, as the flake package `shell` (`self'.packages.shell` in ./home.nix, its
# home-manager module). The package itself is ./nix/package.nix; development happens in devenv
# (./devenv.nix).
{ pkgs, inputs, ... }:
pkgs.callPackage ./nix/package.nix { craneLib = inputs.crane.mkLib pkgs; }
