{
  den.aspects.core.boot = {
    nixos = {
      boot = {
        loader = {
          systemd-boot = {
            enable = true;
            configurationLimit = 5;
          };
          efi.canTouchEfiVariables = true;
        };
        # Full magic SysRq (default 16 only allows sync), so REISUB works when the
        # session is wedged.
        kernel.sysctl."kernel.sysrq" = 1;
      };
    };
  };
}
