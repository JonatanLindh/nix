# Facts about my hosts and users that aspects and policies read (host.gpu,
# user.sshKey, …). Set in hosts/<name>.nix.
{ den, lib, ... }:
{
  # The SSH keys across all my hosts, for aspects to take as an argument
  # (`{ sshKeys, ... }:`):
  #   sshKeys.hosts     every host (each has sshHostKey)
  #   sshKeys.users     { user, host, key } for each user with a key on a host
  #   sshKeys.of name   the entries of one user
  _module.args.sshKeys = rec {
    hosts = lib.concatMap lib.attrValues (lib.attrValues den.hosts);
    users = lib.concatMap (
      h:
      lib.mapAttrsToList (_: u: {
        user = u.name;
        host = h.name;
        key = u.sshKey;
      }) (lib.filterAttrs (_: u: u.sshKey != null) h.users)
    ) hosts;
    of = name: lib.filter (k: k.user == name) users;
  };

  # My phone (not a host this flake builds), for aspects to take as an argument
  # (`{ phone, ... }:`): the shell's phone pill (graphical/shell.nix) and KDE Connect
  # (graphical/session.nix).
  #   phone.kdeconnect   KDE Connect's id for it: made once by the app, it changes only when the
  #                      app is reinstalled or its data cleared (then pair again and update it)
  #   phone.peer         its Tailscale name
  #   phone.address      its Tailscale address, where KDE Connect looks for it
  _module.args.phone = {
    kdeconnect = "284386721dfc43e9ac559032ee1cf536";
    peer = "pixel-7-pro";
    address = "100.111.145.37";
  };

  # My domain, for aspects to take as an argument (`{ domain, ... }:`). Its
  # registrar and DNS are Cloudflare; hosts get certificates for
  # <host>.<domain>, *.<host>.<domain> and *.<domain> (services/acme.nix).
  _module.args.domain = "lindh.dev";

  # My tailnet's MagicDNS name, for aspects to take as an argument
  # (`{ tailnet, ... }:`): each device is also <name>.<tailnet>.
  _module.args.tailnet = "at-mohs.ts.net";

  # Services at <service>.<domain>, by the host that serves them
  # (services/proxy), for what other devices keep: apps that store a server's
  # address follow a service to another host. Each has a CNAME at Cloudflare
  # to <host>.<domain>; to move one, change its host here and its CNAME there
  # (and copy its /var/lib/<service>, with it stopped on both).
  _module.args.shared = {
    jellyfin = "desktop";
    audiobookshelf = "desktop";
    seerr = "desktop";
    readmeabook = "desktop";
    status = "desktop";
  };

  den.schema.host =
    { config, lib, ... }:
    {
      options = {
        owner = lib.mkOption {
          type = lib.types.str;
          default =
            let
              users = lib.attrNames config.users;
            in
            if lib.length users == 1 then
              lib.head users
            else
              throw "host ${config.name} has ${toString (lib.length users)} users: set its `owner`";
          defaultText = "the host's only user";
          description = ''
            The account that runs this machine: the Tailscale operator
            (core/tailscale.nix), 1Password's polkit owner, the owner of nix's
            access-token file (core/secrets.nix), where nh finds this flake
            (core/nix.nix), and who remote builds log in as (core/remote-build.nix).
          '';
        };

        gpu = lib.mkOption {
          type = lib.types.enum [
            "amd"
            "intel"
            "nvidia"
          ];
          description = "GPU vendor; the host gets <hardware/gpu/<vendor>> (aspects/hardware/gpu.nix).";
        };

        march = lib.mkOption {
          type = lib.types.str;
          example = "znver5";
          description = ''
            The CPU's microarchitecture, as gcc's -march and rustc's -C target-cpu
            name it. What packages built for this host alone are tuned for
            (greycard, in applications/graphics.nix); never "native", which would tune for
            whichever machine builds it, a remote builder included.
          '';
        };

        hdds = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Spinning drives, by their /dev/disk/by-id name: spun down when idle and SMART-watched (aspects/hardware/hdd.nix).";
        };

        builder = lib.mkOption {
          type = lib.types.nullOr lib.types.attrs;
          default = null;
          description = "This host builds for others (aspects/core/remote-build.nix): its nix.buildMachines entry.";
        };

        sshHostKey = lib.mkOption {
          type = lib.types.str;
          description = ''
            /etc/ssh/ssh_host_ed25519_key.pub: my other machines trust it
            (core/ssh.nix), and sops-nix decrypts the host's secrets with it
            (core/secrets.nix).
          '';
        };

        nixDaemonKey = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "/etc/nix/builder_ed25519.pub, the key this host's nix-daemon uses for remote builds (core/remote-build.nix).";
        };

        remoteBuilder = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "Host to offload builds to (`just switch-remote`).";
        };
      };
    };

  den.schema.user =
    { lib, ... }:
    {
      options.sshKey = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = ''
          The user's ~/.ssh/id_ed25519.pub on this host: SSH into my other
          machines (core/ssh.nix), signing commits (applications/dev/git.nix),
          and editing sops secrets (core/secrets.nix).
        '';
      };
    };
}
