# git and jj, signing with my SSH key. Who I am is in the user aspect.
{
  inputs,
  lib,
  sshKeys,
  ...
}:
{
  flake-file.inputs.gitalias = {
    url = "github:GitAlias/gitalias";
    flake = false;
  };

  den.aspects.applications.dev.git = {
    nixos =
      { pkgs, ... }:
      {
        programs.git = {
          enable = true;
          package = pkgs.gitFull;
          lfs.enable = true;
          config.credential.helper = "libsecret";
        };
      };

    homeManager =
      { config, pkgs, ... }:
      let
        # My keys, trusted when verifying commit signatures
        allowedSigners = pkgs.writeText "allowed_signers" (
          lib.concatMapStrings (key: "${config.programs.git.settings.user.email} ${key}\n") (
            map (k: k.key) (sshKeys.of config.home.username)
          )
        );
      in
      {
        programs.git = {
          enable = true;
          settings = {
            user.signingkey = "~/.ssh/id_ed25519.pub";
            gpg.format = "ssh";
            gpg.ssh.allowedSignersFile = "${allowedSigners}";
            commit.gpgsign = true;
            push.autoSetupRemote = true;
          };
          includes = [ { path = "${inputs.gitalias}/gitalias.txt"; } ];
        };

        programs.jujutsu = {
          enable = true;
          settings = {
            ui.default-command = "log";
            signing = {
              behavior = "drop";
              backend = "ssh";
              key = "~/.ssh/id_ed25519.pub";
              backends.ssh.allowed-signers = "${allowedSigners}";
            };
            # Sign my own unsigned commits when pushing.
            revsets.git-sign-on-push = "~signed() & mine()";
          };
        };
      };
  };
}
