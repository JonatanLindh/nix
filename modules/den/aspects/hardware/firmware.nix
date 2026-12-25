{
  den.aspects.hardware.firmware = {
    nixos =
      { pkgs, ... }:
      {
        ##CHECK: nixpkgs_cached(gnustep-base)
        # enableAllFirmware's facetimehd-calibration unpacks with unar, built on
        # gnustep-base, whose configure fails with clang 23 (-fconstant-string-class)
        nixpkgs.overlays = [
          (_: prev: {
            gnustep-base = prev.gnustep-base.override { clangStdenv = prev.llvmPackages_21.stdenv; };
          })
        ];
        hardware = {
          enableAllFirmware = true;
          firmware = [ pkgs.linux-firmware ];
        };
        services.fwupd.enable = true;
      };
  };
}
