{
  den.aspects.hardware.bluetooth = {
    nixos = {
      hardware.bluetooth = {
        enable = true;
        powerOnBoot = true;
        # Shows battery charge of connected devices on supported adapters
        settings.General.Experimental = true;
      };
      services.blueman.enable = true;
    };

    homeManager = {
      services.blueman-applet.enable = true;
    };
  };
}
