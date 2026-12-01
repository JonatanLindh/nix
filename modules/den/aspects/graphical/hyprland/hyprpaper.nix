# Wallpapers.
{
  den.aspects.graphical.hyprland = {
    homeManager =
      { config, ... }:
      {
        services.hyprpaper = {
          enable = true;
          settings = {
            splash = false;

            wallpaper = [
              {
                monitor = "desc:Technical Concepts Ltd 27R83U X2414000812";
                path = "${config.home.homeDirectory}/Pictures/Wallpapers/stream/crop1.jpg";
                fit_mode = "cover";
              }
              {
                monitor = "desc:Technical Concepts Ltd 27R83U X2414000123";
                path = "${config.home.homeDirectory}/Pictures/Wallpapers/stream/crop2.jpg";
                fit_mode = "cover";
              }
              {
                monitor = "";
                path = "${config.home.homeDirectory}/Pictures/Wallpapers/wallpaper.jpg";
                fit_mode = "cover";
              }
            ];
          };
        };
      };
  };
}
