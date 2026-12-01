# App launcher.
{
  den.aspects.graphical.hyprland = {
    homeManager = {
      services.hyprlauncher = {
        enable = true;
        settings = {
          ui = {
            window_size = "600 400";
          };
        };

      };
    };
  };
}
