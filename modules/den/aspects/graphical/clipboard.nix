{
  den.aspects.graphical.clipboard = {
    homeManager =
      { pkgs, ... }:
      {
        # Clipboard history store; a bar panel can list it later (`cliphist list`).
        services.cliphist = {
          enable = true;
          allowImages = true;
        };
        home.packages = [ pkgs.wl-clipboard ]; # wl-copy / wl-paste
      };
  };
}
