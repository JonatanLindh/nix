# General development tools, and ports for local dev servers.
{
  den.aspects.applications.dev.tools = {
    nixos =
      { pkgs, ... }:
      {
        environment.systemPackages = with pkgs; [
          gcc
          pkg-config
          libsecret
          perf
          just
          android-tools
          github-cli
        ];
        networking.firewall.allowedTCPPorts = [
          3000
          8080
        ];
      };

    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          uv
          clang-tools
          clang
          graphviz
        ];
        programs.devenv.enable = true;
      };
  };
}
