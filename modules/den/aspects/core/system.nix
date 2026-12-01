# The rest of a usable system: sudo, disks, dynamic binaries, /bin/bash.
{
  den.aspects.core.system = {
    nixos =
      { pkgs, ... }:
      {
        security.sudo-rs.enable = true;
        services.udisks2.enable = true;

        programs.nix-ld.enable = true;
        # Third-party scripts (e.g. Claude Code plugins' hooks) use `#!/bin/bash`; NixOS only
        # ships /bin/sh. Same bash as /bin/sh.
        systemd.tmpfiles.rules = [ "L+ /bin/bash - - - - ${pkgs.bashInteractive}/bin/bash" ];
      };
  };
}
