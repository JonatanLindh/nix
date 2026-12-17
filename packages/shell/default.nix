# The desktop shell, on rune, as the flake package `shell`. The package itself is
# ./nix/package.nix; development happens in devenv (./devenv.nix).
{ pkgs, inputs, ... }:
pkgs.callPackage ./nix/package.nix { craneLib = inputs.crane.mkLib pkgs; }
