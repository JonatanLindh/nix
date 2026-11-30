# Secrets with sops-nix. Who can read which file: secrets/recipients.nix.
# Hosts decrypt with their SSH host key at activation, into /run/secrets
# (never the store).
{
  config,
  inputs,
  pkgs,
  ...
}:
{
  imports = [ inputs.sops-nix.nixosModules.sops ];

  sops = {
    defaultSopsFile = ../../secrets/common.yaml;
    # The host key as is (age's native SSH support), matching the ssh-ed25519
    # host keys in ssh-keys.nix; no conversion to an age key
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
      # Read by nix as the user, not only by the daemon
      owner = "jonatan";
    };
  };

  # `!include` skips a missing file, e.g. before the first activation
  nix.extraOptions = ''
    !include ${config.sops.templates."nix-access-tokens.conf".path}
  '';

  environment.systemPackages = [ pkgs.sops ];
}
