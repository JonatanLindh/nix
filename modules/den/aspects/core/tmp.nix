# Where /tmp lives, chosen per host: `(<core/tmp> "ram")` puts it in a tmpfs
# (at most half the RAM, gone at shutdown); `(<core/tmp> "disk")` keeps it on
# disk and empties it at boot. Nix builds don't use it either way (they run in
# /nix/var/nix/builds).
{ lib, ... }:
{
  den.aspects.core.tmp =
    where:
    assert lib.assertOneOf "<core/tmp>" where [
      "ram"
      "disk"
    ];
    {
      name = "tmp(${where})";
      nixos = {
        boot.tmp =
          {
            ram.useTmpfs = true;
            disk.cleanOnBoot = true;
          }
          .${where};
      };
    };
}
