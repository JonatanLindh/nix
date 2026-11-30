# den on flake-parts: what every host and user gets from the framework.
{
  den,
  inputs,
  lib,
  ...
}:
{
  imports = [ inputs.den.flakeModule ];

  den.default.includes = [
    den.batteries.hostname # networking.hostName from den.hosts
    den.batteries.inputs' # inputs'.<input>.packages.<name>, system already picked
    den.batteries.self' # self'.packages.shell
  ];

  # Users get Home Manager
  den.schema.user.classes = lib.mkDefault [ "homeManager" ];

  # A user's aspects never change its hosts (den's behaviour from 2027-01-01)
  den.migrations.user-host-content.acknowledged = true;

  # The plain modules under modules/ take `inputs`, some in `imports`, which
  # only specialArgs can serve. Aspects use the `inputs` of their own file.
  den.schema.host = {
    instantiate =
      args:
      inputs.nixpkgs.lib.nixosSystem (
        args
        // {
          specialArgs = { inherit inputs; };
        }
      );
  };

  perSystem =
    { pkgs, ... }:
    {
      packages.shell = import ../packages/shell { inherit pkgs inputs; };
      formatter = pkgs.nixfmt-tree;
    };
}
