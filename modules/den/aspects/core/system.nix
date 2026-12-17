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
        # ships /bin/sh. Same bash as /bin/sh. /bin is a link to usr/bin.
        systemd.tmpfiles.rules = [ "L+ /usr/bin/bash - - - - ${pkgs.bashInteractive}/bin/bash" ];

        # The binsh snippet turns a /bin directory into a link to usr/bin, and
        # fails if that directory holds anything but sh: drop our old /bin/bash
        # first. Only needed on a host's first switch to the merged /bin; remove
        # once every host has made it (`[ -L /bin ]` on desktop, nas and xps).
        system.activationScripts.binBashUsrMerge = ''
          if [ -d /bin ] && [ ! -L /bin ]; then rm -f /bin/bash; fi
        '';
        system.activationScripts.binsh.deps = [ "binBashUsrMerge" ];
      };
  };
}
