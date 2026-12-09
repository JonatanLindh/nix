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
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          darktable
          gimp3
          imagemagick
        ];
      };

    # Only on hosts that edit raw photos.
    greycard = {
      homeManager =
        { self', host, ... }:
        {
          # Tuned for this host's CPU; built on a remote builder too.
          home.packages = [ (self'.packages.greycard.override { targetCpu = host.march; }) ];
        };
    };
  };
}
