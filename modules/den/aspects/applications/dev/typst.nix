{
  den.aspects.applications.dev.typst = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          typst
          tinymist
          typstyle
        ];
      };
  };
}
