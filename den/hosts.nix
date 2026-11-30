# My machines, and the facts about them that aspects read (host.gpu, …).
{
  den.schema.host =
    { lib, ... }:
    {
      options = {
        gpu = lib.mkOption {
          type = lib.types.enum [
            "amd"
            "nvidia"
          ];
          description = "GPU vendor; the host gets den.aspects.gpu.<vendor> (gpu.nix).";
        };
        builder = lib.mkOption {
          type = lib.types.nullOr lib.types.attrs;
          default = null;
          description = "This host builds for others (remote-build.nix): its nix.buildMachines entry.";
        };
        remoteBuilder = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "Host to offload builds to (`just switch-remote`).";
        };
      };
    };

  den.hosts.x86_64-linux = {
    desktop = {
      gpu = "amd";
      builder = {
        maxJobs = 32;
        speedFactor = 2;
        supportedFeatures = [
          "nixos-test"
          "benchmark"
          "big-parallel"
          "kvm"
        ];
        # ssh-keys.nix desktop.host with its comment, base64 as nix.buildMachines wants it
        publicHostKey = "c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSUc0QlgyNFF3NEF1RXkwRVM1cFFGTlRtb3ZIaTI5clNwT0V0MFc3NWlMNEEgcm9vdEBkZXNrdG9w";
      };
      users.jonatan = { };
    };

    xps = {
      gpu = "nvidia";
      remoteBuilder = "desktop";
      users.jonatan = { };
    };
  };
}
