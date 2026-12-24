# The XPS laptop: Intel iGPU with an NVIDIA dGPU (PRIME offload).
{ __findFile, ... }:
{
  den.hosts.x86_64-linux.xps = {
    gpu = "nvidia";
    march = "tigerlake"; # i7-11800H
    sshHostKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPBlJX30Dr29k/14BddoWWrpoTBk7MLjrrojR2zGuagD";
    nixDaemonKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIERzLVJj4DEbWkZrMjIyDrqITntUYAVx1n8+V7Ws1W/8";
    remoteBuilder = "desktop";
    users.jonatan.sshKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAYZiCozfeIMXyScCxQY3tnayaBxk51/wsrgGZGPYxZu";
  };

  den.aspects.xps = {
    includes = [
      <roles/default>
      (<core/tmp> "ram")
      <roles/workstation>
      <roles/dev>
      <roles/gaming>
      <hardware/laptop>
    ];

    homeManager =
      { config, lib, ... }:
      {
        # The shim's mpv (gpu-api=vulkan) creates a device on every Vulkan
        # driver it sees; on the NVIDIA one that holds a runtime PM reference
        # and keeps the dGPU out of D3cold for as long as the shim runs.
        systemd.user.services.jellyfin-mpv-shim = lib.mkIf config.services.jellyfin-mpv-shim.enable {
          Service.Environment = [
            "VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json"
          ];
        };
      };

    nixos =
      { pkgs, ... }:
      {
        imports = [ ../../../hosts/xps/hardware-configuration.nix ];

        boot = {
          kernelPackages = pkgs.linuxPackages_latest;

          # WiFi speed is slow and crashes by default (https://bugzilla.kernel.org/show_bug.cgi?id=213381)
          # Tuning based on iwlwifi reference(https://wiki.archlinux.org/title/Network_configuration/Wireless#iwlwifi)
          # power_save=0: the driver turned it back on at every reconnect, overriding
          # TLP's WIFI_PWR_ON_AC=off; incoming traffic then waited for the card to wake
          # (60% loss, up to 600 ms on the LAN). TLP still decides AC vs battery.
          extraModprobeConfig = "options iwlwifi power_save=0 11n_disable=8";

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

        # upower's default critical-battery action, HybridSleep, wedges the dGPU:
        # the driver's kernel suspend notifier fails on the thaw after the image
        # is written, and every later suspend fails until a reboot (lid closed,
        # fans and screen on). Plain hibernate powers off instead of thawing.
        ##CHECK: github_release_newer(NVIDIA/open-gpu-kernel-modules, 620.85.02)
        ## Report only, change nothing: a new driver may fix it; test hybrid
        ## sleep (systemctl hybrid-sleep) on the xps before removing this.
        services.upower.criticalPowerAction = "Hibernate";

        hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];

        services.resolved.enable = true;
        # Runtime PM "on" while on AC would keep the dGPU's root port awake and block D3cold
        services.tlp.settings.RUNTIME_PM_DENYLIST = "00:01.0";

        system.stateVersion = "24.05"; # initial nixos state
      };
  };
}
