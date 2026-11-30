# Every host: the shared modules, boot, nixpkgs and how Home Manager runs.
{ den, inputs, ... }:
{
  den.aspects.base.nixos = {
    imports = [ ../modules/nixos/common.nix ];

    boot = {
      loader = {
        systemd-boot = {
          enable = true;
          configurationLimit = 5;
        };
        efi.canTouchEfiVariables = true;
      };
      tmp.useTmpfs = true;
    };

    nixpkgs = {
      overlays = [ inputs.nix-vscode-extensions.overlays.default ];
      config.allowUnfree = true;
    };

    home-manager = {
      useGlobalPkgs = true;
      useUserPackages = true;
      extraSpecialArgs = { inherit inputs; };
    };
  };

  den.schema.host.includes = [ den.aspects.base ];
}
