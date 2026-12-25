# General development tools, and ports for local dev servers.
{
  den.aspects.applications.dev.tools = {
    nixos =
      { pkgs, ... }:
      {
        ##CHECK: nixpkgs_locked(606791)
        # nixComponents_git takes libgit2 2.x, which devenv's older nix fork
        # (2.35) doesn't build against; Home Manager's devenv shares this
        # overlay (useGlobalPkgs)
        nixpkgs.overlays = [
          (_: prev: {
            devenv = prev.devenv.override {
              nixVersions = prev.nixVersions // {
                nixComponents_git = prev.nixVersions.nixComponents_git.overrideScope (
                  _: _: { libgit2 = prev.libgit2; }
                );
              };
            };
          })
        ];
        environment.systemPackages = with pkgs; [
          gcc
          pkg-config
          libsecret
          perf
          just
          android-tools
          github-cli
        ];
        # Not 8080: on the desktop that's qBittorrent's web UI (services/arr),
        # which must stay off the LAN
        networking.firewall.allowedTCPPorts = [ 3000 ];
      };

    homeManager =
      { pkgs, ... }:
      {
        home.packages = with pkgs; [
          # A python3 on PATH for scripts (uv doesn't provide one; its
          # projects can still pick their own)
          python3
          uv
          clang-tools
          clang
          graphviz
        ];
        programs.devenv.enable = true;
      };
  };
}
