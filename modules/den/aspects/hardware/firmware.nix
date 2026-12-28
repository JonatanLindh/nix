{
  den.aspects.hardware.firmware = {
    nixos =
      { pkgs, ... }:
      {
        hardware = {
          enableAllFirmware = true;
          firmware = [ pkgs.linux-firmware ];
        };
        services.fwupd.enable = true;
      };
  };
}
