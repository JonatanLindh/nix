{
  den.aspects.applications.dev.nix = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          nil
          nixd
          nixfmt
        ];
      };
  };
}
