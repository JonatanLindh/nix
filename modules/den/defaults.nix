# den itself: its flake module, what every host and user gets, and the
# <aspect/path> shorthand.
{
  den,
  inputs,
  lib,
  ...
}:
{
  imports = [ inputs.den.flakeModule ];

  # den is pinned to a release: it is being rebuilt on gen (sini), so its
  # APIs move between releases, and an upgrade should be a decision, not a
  # weekly update.
  ##CHECK: github_release_newer(denful/den, v0.20.0)
  ## Report only, change nothing. Upgrading den is done by hand: read the
  ## release's migration notes, then change the tag here and in this marker.
  flake-file.inputs.den.url = "github:denful/den/v0.20.0";

  # `<core/nix>` is den.aspects.core.nix and `<den/primary-user>` a battery.
  # A file that uses them takes `__findFile` as an argument.
  _module.args.__findFile = den.lib.__findFile;

  den.default.includes = [
    den.batteries.hostname # networking.hostName from den.hosts
    den.batteries.inputs' # inputs'.<input>.packages.<name>, system already picked
    den.batteries.self' # self'.packages.shell
  ];

  # Users get Home Manager, and take what their hosts' aspects put in it
  # (host-aspects), so an aspect keeps its system and home sides together.
  den.schema.user.classes = lib.mkDefault [ "homeManager" ];
  den.schema.user.includes = [ den.batteries.host-aspects ];

  # A user's aspects never change its hosts (den's behaviour from 2027-01-01)
  den.migrations.user-host-content.acknowledged = true;

  perSystem =
    { pkgs, ... }:
    {
      formatter = pkgs.nixfmt-tree;
    };
}
