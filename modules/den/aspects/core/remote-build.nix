# Remote builds between my machines. A host with `remoteBuilder` offloads to
# that host (`just switch-remote`); a host with `builder` lets those clients'
# nix-daemon in, restricted to the daemon, with the client's nixDaemonKey.
{ den, lib, ... }:
let
  hostsOn = host: lib.attrValues den.hosts.${host.system};
  clientsOf = host: lib.filter (h: h.remoteBuilder == host.name) (hostsOn host);
in
{
  den.aspects.core.remote-build = {
    client = {
      nixos =
        { host, ... }:
        let
          builder = den.hosts.${host.system}.${host.remoteBuilder};
        in
        {
          # Only when asked: `just switch-remote`
          nix.distributedBuilds = false;
          nix.settings.builders-use-substitutes = true;
          nix.buildMachines = [
            (
              builder.builder
              // {
                hostName = builder.hostName;
                protocol = "ssh-ng";
                system = builder.system;
                sshUser = builder.owner;
                # nix-daemon runs as root without an agent, so it needs a passphrase-less key
                sshKey = "/etc/nix/builder_ed25519";
              }
            )
          ];
        };
    };

    builder = {
      nixos =
        { host, config, ... }:
        {
          users.users.${host.owner}.openssh.authorizedKeys.keys = map (
            client:
            "restrict,command=\"${config.nix.package}/bin/nix-daemon --stdio\" ${client.nixDaemonKey} ${client.name} nix-daemon"
          ) (clientsOf host);
        };
    };
  };

  den.policies.remote-build =
    { host, ... }:
    lib.optional (host.remoteBuilder != null) (
      den.lib.policy.include den.aspects.core.remote-build.client
    )
    ++ lib.optional (host.builder != null) (
      den.lib.policy.include den.aspects.core.remote-build.builder
    );
  den.schema.host.includes = [ den.policies.remote-build ];
}
