{
  den.aspects.applications.messaging = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          vesktop
          slack
        ];
      };
  };
}
