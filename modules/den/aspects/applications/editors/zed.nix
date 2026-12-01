{
  den.aspects.applications.editors.zed = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = [ pkgs.zed-editor ];
      };
  };
}
