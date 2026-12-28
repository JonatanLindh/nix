# Secrets with sops-nix. Hosts decrypt with their SSH host key at activation,
# into /run/secrets (never the store); I edit them with my user key.
#
# Who can read which file is `recipients` below, from the keys in
# hosts/<name>.nix. .sops.yaml is generated from it (`just sops-config`), and
# `just check` fails when it is stale or a file is encrypted to other keys.
# After changing a file's keys: `just sops-config`, then
# `sops updatekeys secrets/<file>.yaml` (needs a key that can already read it).
{
  inputs,
  lib,
  self,
  sshKeys,
  ...
}:
let
  userKeys = map (k: k.key) sshKeys.users;
  hostKeys = map (h: h.sshHostKey) sshKeys.hosts;
  hostKeysOf = names: map (h: h.sshHostKey) (lib.filter (h: lib.elem h.name names) sshKeys.hosts);

  recipients = {
    # Secrets every host gets
    "secrets/common.yaml" = userKeys ++ hostKeys;
    # The arr stack's: AirVPN's WireGuard keys, qBittorrent's login
    "secrets/arr.yaml" = userKeys ++ hostKeysOf [ "desktop" ];
    # Cloudflare's DNS token, for certificates (services/acme)
    "secrets/acme.yaml" =
      userKeys
      ++ hostKeysOf [
        "desktop"
        "nas"
      ];
    # The addresses let in to Jellyfin from the internet (services/jellyfin-remote)
    "secrets/jellyfin.yaml" =
      userKeys
      ++ hostKeysOf [
        "desktop"
        "nas"
      ];
  };
in
{
  # .sops.yaml is .#sops.config. JSON is valid YAML, so the file is JSON
  # under a comment.
  flake.sops = {
    inherit recipients;
    config = ''
      # Generated from modules/den/aspects/core/secrets.nix by `just sops-config`; do not edit.
      ${builtins.toJSON {
        creation_rules = map (file: {
          path_regex = "^${builtins.replaceStrings [ "." ] [ "\\." ] file}$";
          key_groups = [ { age = recipients.${file}; } ];
        }) (builtins.attrNames recipients);
      }}
    '';
  };

  # `nix flake check` (or check-sops.sh): .sops.yaml is current and every
  # file is encrypted to exactly its recipients. Needs no key.
  perSystem =
    { pkgs, ... }:
    {
      checks.sops = pkgs.runCommand "check-sops" { } ''
        status=0
        if ! diff -q ${pkgs.writeText "sops.yaml" self.sops.config} ${self}/.sops.yaml >/dev/null; then
          echo ".sops.yaml is out of date with the recipients in modules/den/aspects/core/secrets.nix: run \`just sops-config\`"
          status=1
        fi
        ${lib.concatStrings (
          lib.mapAttrsToList (file: keys: ''
            if [ ! -e ${self}/${file} ]; then
              echo "${file} has recipients but is missing"
              status=1
            elif [ "$(sed -nE 's/^ *recipient: (.*)$/\1/p' ${self}/${file} | LC_ALL=C sort | paste -sd ' ')" \
              != ${lib.escapeShellArg (toString (builtins.sort builtins.lessThan keys))} ]; then
              echo "${file} is not encrypted to its recipients: run \`sops updatekeys ${file}\`"
              status=1
            fi
          '') recipients
        )}
        [ "$status" -eq 0 ] || exit 1
        echo "sops: .sops.yaml and secrets/ match their recipients"
        touch $out
      '';
    };

  flake-file.inputs.sops-nix = {
    url = "github:Mic92/sops-nix";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  den.aspects.core.secrets = {

    nixos =
      {
        config,
        host,
        pkgs,
        ...
      }:
      {
        imports = [ inputs.sops-nix.nixosModules.sops ];

        sops = {
          defaultSopsFile = ../../../../secrets/common.yaml;
          # The host key as is (age's native SSH support), matching sshHostKey
          # in hosts/<name>.nix; no conversion to an age key
          age.sshKeyFile = "/etc/ssh/ssh_host_ed25519_key";
          age.sshKeyPaths = [ ];
          gnupg.sshKeyPaths = [ ];

          # Fine-grained token without permissions: GitHub fetches by nix get the
          # authenticated rate limit.
          secrets.github-token = { };
          templates."nix-access-tokens.conf" = {
            content = ''
              access-tokens = github.com=${config.sops.placeholder.github-token}
            '';
            # Read by nix as the host's owner, not only by the daemon
            owner = host.owner;
          };
        };

        # `!include` skips a missing file, e.g. before the first activation
        nix.extraOptions = ''
          !include ${config.sops.templates."nix-access-tokens.conf".path}
        '';

        environment.systemPackages = [ pkgs.sops ];
      };

  };
}
