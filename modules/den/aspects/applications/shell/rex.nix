# Rex, the terminal multiplexer from Superlogical: a personal server on every
# host, and the Rex Rune client (unofficial, native Linux) where I sit.
{ inputs, ... }:
{
  flake-file.inputs = {
    # The stable channel; flake.lock records the exact release.
    # `nix flake update rex` moves to the newest one.
    rex = {
      url = "https://pkgs.superlogical.com/rex/nix/stable.tar.gz";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Keeps its own nixpkgs: it needs a newer Rust and Zig than ours may
    # have, and the rex-rune cache only hits with its own pin. A release,
    # not master: master is pushed to the cache best effort, releases always.
    ##CHECK: github_release_newer(shuv1337/rex-rune, v0.23.1)
    ## Keep this marker, with its tag set to the new release (here and in
    ## the url below), then run `just write-flake`.
    rex-rune.url = "github:shuv1337/rex-rune/v0.23.1";
  };

  den.aspects.applications.shell.rex = {
    nixos =
      { host, ... }:
      {
        # Keep the owner's user services (and so the Rex server and its
        # sessions) running when logged out, and start them at boot.
        users.users.${host.owner}.linger = true;
      };

    homeManager =
      { config, lib, ... }:
      {
        imports = [ inputs.rex.homeManagerModules.default ];

        # The rex command, its terminfo and ssh guard, and a personal server
        # as the systemd user service `rex`, reached here on its local socket
        # and from my other machines over SSH. A switch doesn't restart it
        # (that would end every session): `systemctl --user restart rex`.
        services.rex.enable = true;

        # Teach Claude Code to use Rex: its skill, and a hook that tells it at
        # the start which terminal it's in. By Rex's own setup, which fits them
        # to its version, after Home Manager merged Claude Code's settings.
        home.activation.rexSkill = lib.mkIf config.programs.claude-code.enable (
          lib.hm.dag.entryAfter [ "claudeCodeSettings" ] ''
            run ${lib.getExe config.services.rex.package} skill setup --agent claude --session-naming \
              || warnEcho "rex skill setup failed"
          ''
        );
      };

    # Rex Rune, which attaches to Rex servers here and over SSH or the tailnet
    client = {
      nixos = {
        nix.settings = {
          extra-substituters = [ "https://rex-rune.cachix.org" ];
          extra-trusted-public-keys = [
            "rex-rune.cachix.org-1:a4YAUumUdnqntmKL5x1x7tg5v6JQ7Th2S8oBIZlO71E="
          ];
        };
      };

      homeManager =
        { inputs', ... }:
        {
          home.packages = [ inputs'.rex-rune.packages.default ];
          # Rex Rune checks for releases it can't install itself
          home.sessionVariables.REX_RUNE_NO_UPDATE_CHECK = "1";
        };
    };
  };
}
