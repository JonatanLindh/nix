# SSH between my machines: the server, known host keys, and client defaults.
# A user can log in to a host from any machine where they have a key
# (user.sshKey in hosts/<name>.nix).
{ lib, sshKeys, ... }:
{
  den.aspects.core.ssh = {
    nixos =
      { host, ... }:
      {
        services.openssh = {
          enable = true;
          settings = {
            PasswordAuthentication = false;
            KbdInteractiveAuthentication = false;
          };
        };

        # Trust my machines' host keys up front (no first-connection prompt), and
        # notice when one changes
        programs.ssh.knownHosts =
          lib.listToAttrs (
            map (h: {
              inherit (h) name;
              value = {
                hostNames = [ h.name ];
                publicKey = h.sshHostKey;
              };
            }) sshKeys.hosts
          )
          // {
            # My router (not a host this flake builds), on Tailscale and the LAN
            router = {
              hostNames = [
                "router"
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
            SetEnv = {
              TERM = "xterm-256color";
            };
          };
        };
      };
    };
  };
}
