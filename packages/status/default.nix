# The home server's status pages, as the flake package `status`
# (modules/den/aspects/services/status.nix runs it). The package itself is
# ./nix/package.nix; README.md has how to work on it.
{ pkgs, inputs, ... }:
pkgs.callPackage ./nix/package.nix { craneLib = inputs.crane.mkLib pkgs; }
