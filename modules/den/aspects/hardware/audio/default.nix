# PipeWire, and EasyEffects with my headphones' EQ preset (hosts pick the
# device it autoloads for).
{
  den.aspects.hardware.audio = {
    nixos = {
      services.pulseaudio.enable = false;
      security.rtkit.enable = true;
      services.pipewire = {
        enable = true;
        alsa.enable = true;
        alsa.support32Bit = true;
        pulse.enable = true;

        extraConfig.pipewire."99-stable-quantum" = {
          "context.properties" = {
            "default.clock.quantum" = 1024;
            "default.clock.min-quantum" = 1024;
          };
        };
      };

      # EasyEffects keeps its settings in dconf
      programs.dconf.enable = true;
    };

    homeManager = {
      services.easyeffects.enable = true;
      xdg.dataFile."easyeffects/output/DT_990.json".source = ./DT_990.json;
    };
  };
}
