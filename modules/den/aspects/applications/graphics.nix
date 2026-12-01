# Editing photos and images.
{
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
  };
}
