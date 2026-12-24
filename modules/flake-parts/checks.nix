# `nix flake check` builds every flake check: markers and eval-<host> below,
# check-flake-file (flake-file), sops (core/secrets.nix) and hyprland-<host>
# (graphical/hyprland). CI runs it (.tangled/workflows/check.yml).
{ lib, self, ... }:
{
  perSystem =
    { pkgs, system, ... }:
    {
      checks = {
        # Syntax and function names of ##CHECK: markers; runs no checks
        markers =
          pkgs.runCommand "check-markers"
            {
              nativeBuildInputs = [
                pkgs.just
                pkgs.python3
              ];
            }
            ''
              cd ${self}
              python3 -I .github/scripts/checks.py --validate
              touch $out
            '';
      }
      # Each host evaluates completely: its system's derivation path, without
      # building it. `nix flake check`'s own check of nixosConfigurations only
      # evaluates the toplevel far enough to see it is a derivation.
      //
        lib.mapAttrs'
          (
            host: nixos:
            lib.nameValuePair "eval-${host}" (
              pkgs.writeText "eval-${host}" (
                builtins.unsafeDiscardStringContext nixos.config.system.build.toplevel.drvPath
              )
            )
          )
          (
            lib.filterAttrs (_: nixos: nixos.pkgs.stdenv.hostPlatform.system == system) self.nixosConfigurations
          );
    };
}
