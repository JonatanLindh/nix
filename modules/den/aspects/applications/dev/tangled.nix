# Tangled's CLI (`tangled`): pull requests, issues, pipelines and their logs
# from the terminal. Log in once with `tangled auth login <handle>`.
{
  den.aspects.applications.dev.tangled = {
    homeManager =
      { pkgs, ... }:
      {
        home.packages = [ pkgs.tangled-cli ];
      };
  };
}
