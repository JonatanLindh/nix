# Nix itself: settings, caches, nh, and nixpkgs config.
{
  den.aspects.core.nix = {
    nixos =
      { config, host, ... }:
      {
        nix.settings = {
          experimental-features = [
            "nix-command"
            "flakes"
          ];
          trusted-users = [ "@wheel" ];
          cores = 0;
          max-jobs = "auto";
          download-buffer-size = 524288000;
          auto-optimise-store = true;

          extra-substituters = [
            "https://hyprland.cachix.org"
            "https://cache.nixos-cuda.org"
            "https://numtide.cachix.org"
            "https://nix-community.cachix.org"
          ];

          extra-trusted-public-keys = [
            "hyprland.cachix.org-1:a7pgxzMz7+chwVL3/pzj6jIBMioiJM7ypFP8PwtkuGc="
            "cache.nixos-cuda.org:74DUi4Ye579gUqzH4ziL9IyiJBlDpMRn9MBN8oNan9M="
            "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
            "numtide.cachix.org-1:2ps1kLBUWjxIneOy1Ik6cQjb41X0iXVXeHigGmycPPE="
          ];
        };

        nixpkgs.config.allowUnfree = true;

        programs.nh = {
          enable = true;
          # This repo, in the owner's home
          flake = "${config.users.users.${host.owner}.home}/nix";
          clean = {
            enable = true;
            extraArgs = "--keep-since 7d --keep 5";
          };
        };
      };
  };
}
