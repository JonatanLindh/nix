# GNOME's small apps.
{
  den.aspects.applications.gnome = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          baobab # disk usage analyzer
          resources
          gnome-disk-utility
          gnome-font-viewer
          gnome-connections
          loupe # image viewer
          gnome-logs
          papers
        ];
      };
  };
}
