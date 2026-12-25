# SSH between my machines: the server, known host keys, and client defaults.
# A user can log in to a host from any machine where they have a key
# (user.sshKey in hosts/<name>.nix).
{
  lib,
  sshKeys,
  domain,
  tailnet,
  ...
}:
{
  den.aspects.core.ssh = {
    nixos =
      { config, host, ... }:
      {
        # gnome-keyring's agent (gcr-ssh-agent, the only one there can be)
        # sets SSH_AUTH_SOCK in systemd's user environment, which graphical
        # sessions get but SSH logins don't. Their shells fall back to it,
        # unless they have an agent already (forwarded with ssh -A).
        environment.extraInit = lib.mkIf config.services.gnome.gcr-ssh-agent.enable ''
          if [ -z "$SSH_AUTH_SOCK" ] && [ -n "$XDG_RUNTIME_DIR" ]; then
            export SSH_AUTH_SOCK="$XDG_RUNTIME_DIR/gcr/ssh"
          fi
        '';
        programs.fish.shellInit = lib.mkIf config.services.gnome.gcr-ssh-agent.enable ''
          if not set -q SSH_AUTH_SOCK; and set -q XDG_RUNTIME_DIR
            set -gx SSH_AUTH_SOCK "$XDG_RUNTIME_DIR/gcr/ssh"
          end
        '';

        services.openssh = {
          enable = true;
          settings = {
            PasswordAuthentication = false;
            KbdInteractiveAuthentication = false;
          };
        };

        # Trust my machines' host keys up front (no first-connection prompt), and
        # notice when one changes. Under each name a host has: its own, its
        # tailnet name (what Rex Rune and other tailnet tools connect to) and
        # its name under my domain.
        programs.ssh.knownHosts =
          lib.listToAttrs (
            map (h: {
              inherit (h) name;
              value = {
                hostNames = [
                  h.name
                  "${h.name}.${tailnet}"
                  "${h.name}.${domain}"
                ];
                publicKey = h.sshHostKey;
              };
            }) sshKeys.hosts
          )
          // {
            # My router (not a host this flake builds), on Tailscale (as
            # openwrt) and the LAN
            router = {
              hostNames = [
                "router"
                "openwrt"
                "openwrt.${tailnet}"
                "100.68.100.80"
                "192.168.1.1"
              ];
              publicKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICLIASzRwaUaaj2ggxC1eJfepetA2jxbbpxsvlC/IN1W";
            };
          };

        users.users = lib.mapAttrs (_: user: {
          # Each key with the machine it's from as its comment
          openssh.authorizedKeys.keys = map (k: "${k.key} ${k.host}") (sshKeys.of user.name);
        }) host.users;
      };

    homeManager = {
      programs.ssh = {
        enable = true;
        enableDefaultConfig = false;
        settings = {
          "router" = {
            Hostname = "100.68.100.80";
            User = "root";
            IdentityFile = "~/.ssh/id_ed25519";
          };
          "*" = {
            WarnWeakCrypto = "no-pq-kex";
            # Into gnome-keyring's agent (gcr-ssh-agent), once unlocked
            AddKeysToAgent = "yes";
            SetEnv = {
              TERM = "xterm-256color";
            };
          };
        };
      };
    };
  };
}
