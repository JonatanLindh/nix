# Editing photos and images.
{ inputs, ... }:
{
  perSystem =
    { pkgs, ... }:
    {
      packages.greycard = pkgs.callPackage ../../../../packages/greycard {
        craneLib = inputs.crane.mkLib pkgs;
      };
    };

  den.aspects.applications.graphics = {
    homeManager =
      {
        self',
        pkgs,
        host,
        ...
      }:
      {
        home.packages =
          (with pkgs; [
            darktable
            gimp3
            imagemagick
          ])
          # Tuned for this host's CPU; built on a remote builder too.
          ++ [ (self'.packages.greycard.override { targetCpu = host.march; }) ];
      };
  };
}
