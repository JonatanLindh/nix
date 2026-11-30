# The XPS laptop: Intel iGPU with an NVIDIA dGPU (PRIME offload).
{ den, ... }:
{
  den.aspects.xps = {
    includes = [ den.aspects.graphical ];

    nixos =
      { pkgs, ... }:
      {
        imports = [
          ../hosts/xps/hardware-configuration.nix
          ../hosts/xps/tlp.nix
        ];

        boot = {
          # Linux 7.3+ breaks nvidia-open dGPU runtime D3 ("Not supported"): kthreads
          # now start in a nullfs root, so the driver's probe can't open the PCI
          # sysfs config file. Pinned to the 6.18 LTS until the driver is fixed.
          ##CHECK: github_issue_closed(NVIDIA/open-gpu-kernel-modules, 1507)
          ## The fix must also be in the driver nixpkgs ships: compare the release
          ## that fixed it with config.hardware.nvidia.package.version (den/gpu.nix
          ## uses nvidiaPackages.latest). If it is, switch back to
          ## pkgs.linuxPackages_latest and drop this comment; if not, report only.
          kernelPackages = pkgs.linuxPackages_6_18;

          # WiFi speed is slow and crashes by default (https://bugzilla.kernel.org/show_bug.cgi?id=213381)
          # Tuning based on iwlwifi reference(https://wiki.archlinux.org/title/Network_configuration/Wireless#iwlwifi)
          extraModprobeConfig = "options iwlwifi power_save=1 11n_disable=8";

          kernelParams = [
            "snd_intel_dspcfg.dsp_driver=3"
            "i915.enable_fbc=1"
            "i915.enable_guc=3"
          ];
        };

        # The dGPU sleeps unless an app is offloaded to it (nvidia-offload)
        hardware.nvidia = {
          powerManagement = {
            enable = true;
            finegrained = true;
          };
          prime = {
            intelBusId = "PCI:0:2:0";
            nvidiaBusId = "PCI:1:0:0";
            offload = {
              enable = true;
              enableOffloadCmd = true;
            };
          };
        };

        hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];

        services = {
          thermald.enable = true;
          resolved.enable = true;
          upower.enable = true;
        };

        system.stateVersion = "24.05"; # initial nixos state
      };
  };
}
