# Tangled's CLI (`tangled`): pull requests, issues, pipelines and their logs
# from the terminal. Log in once with `tangled auth login <handle>`.
{ inputs, ... }:
{
  ##CHECK: nixpkgs_locked(604155)
  ## nixpkgs has tangled-cli now: install pkgs.tangled-cli instead (in
  ## home.packages, or keep the module and set programs.tangled.package),
  ## and remove the tangled input.
  flake-file.inputs.tangled.url = "git+https://tangled.org/tangled.org/core";

  den.aspects.applications.dev.tangled = {
    homeManager = {
      imports = [ inputs.tangled.homeManagerModules.cli ];
      programs.tangled.enable = true;
    };
  };
}
